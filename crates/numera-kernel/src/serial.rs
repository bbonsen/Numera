//! Serial ports of this computer: 8 data bits, no parity, 1 stop bit; `/dev/…` on macOS and
//! Linux, `COM3` and the like on Windows (that code has not been tried on Windows yet). Live
//! tuning also reaches programs on desktop computers over UDP ([`Channel`]).

use std::time::Duration;

/// Where live tuning talks to a program: a serial port, or `udp://HOST:PORT`.
pub enum Channel {
    Serial(Port),
    Udp(UdpPort),
}

impl Channel {
    pub fn open(name: &str, baud: u32) -> Result<Channel, String> {
        match name.strip_prefix("udp://") {
            Some(address) => Ok(Channel::Udp(UdpPort::open(address)?)),
            None => Ok(Channel::Serial(Port::open(name, baud)?)),
        }
    }

    /// What arrived; waits at most `wait` for it, and gives 0 if there is nothing.
    pub fn read(&mut self, buffer: &mut [u8], wait: Duration) -> Result<usize, String> {
        match self {
            Channel::Serial(p) => p.read(buffer, wait),
            Channel::Udp(p) => p.read(buffer, wait),
        }
    }

    pub fn write(&mut self, data: &[u8]) -> Result<(), String> {
        match self {
            Channel::Serial(p) => p.write(data),
            Channel::Udp(p) => p.write(data),
        }
    }
}

/// A program that answers on a UDP port, such as one generated for a desktop computer.
pub struct UdpPort {
    socket: std::net::UdpSocket,
    name: String,
}

impl UdpPort {
    pub fn open(address: &str) -> Result<UdpPort, String> {
        use std::net::ToSocketAddrs;
        let name = format!("udp://{address}");
        let to = address
            .to_socket_addrs()
            .map_err(|e| format!("{name}: {e} (write udp://HOST:PORT, such as udp://127.0.0.1:17725)"))?
            .next()
            .ok_or_else(|| format!("{name}: no such host"))?;
        let here = match (to.is_ipv4(), to.ip().is_loopback()) {
            (true, true) => "127.0.0.1:0",
            (true, false) => "0.0.0.0:0",
            (false, true) => "[::1]:0",
            (false, false) => "[::]:0",
        };
        let socket = std::net::UdpSocket::bind(here).map_err(|e| format!("{name}: {e}"))?;
        // only its datagrams arrive here
        socket.connect(to).map_err(|e| format!("{name}: {e}"))?;
        Ok(UdpPort { socket, name })
    }

    pub fn read(&mut self, buffer: &mut [u8], wait: Duration) -> Result<usize, String> {
        use std::io::ErrorKind;
        self.socket.set_read_timeout(Some(wait.max(Duration::from_millis(1)))).map_err(|e| format!("{}: {e}", self.name))?;
        match self.socket.recv(buffer) {
            Ok(n) => Ok(n),
            // nothing yet, or nobody listens there (yet)
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted | ErrorKind::ConnectionRefused | ErrorKind::ConnectionReset) => Ok(0),
            Err(e) => Err(format!("{}: {e}", self.name)),
        }
    }

    pub fn write(&mut self, data: &[u8]) -> Result<(), String> {
        use std::io::ErrorKind;
        match self.socket.send(data) {
            Ok(_) => Ok(()),
            Err(e) if matches!(e.kind(), ErrorKind::ConnectionRefused | ErrorKind::ConnectionReset | ErrorKind::WouldBlock | ErrorKind::Interrupted) => Ok(()),
            Err(e) => Err(format!("{}: {e}", self.name)),
        }
    }
}

/// The ports that a board can be on, the likeliest first.
pub fn ports() -> Vec<String> {
    let mut found = Vec::new();
    if cfg!(unix) {
        for e in std::fs::read_dir("/dev").into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let board = ["cu.usb", "ttyACM", "ttyUSB"].iter().any(|p| name.starts_with(p));
            let other = name.starts_with("cu.") && !["Bluetooth", "debug", "wlan"].iter().any(|p| name.contains(p));
            if board || other {
                found.push((!board, format!("/dev/{name}")));
            }
        }
    }
    found.sort();
    #[allow(unused_mut)]
    let mut found: Vec<String> = found.into_iter().map(|p| p.1).collect();
    #[cfg(windows)]
    found.extend(windows::com_ports());
    found
}

#[cfg(not(any(unix, windows)))]
pub struct Port;

#[cfg(not(any(unix, windows)))]
impl Port {
    pub fn open(_name: &str, _baud: u32) -> Result<Port, String> {
        Err("serial ports are not available on this system".into())
    }
    pub fn read(&mut self, _buffer: &mut [u8], _wait: Duration) -> Result<usize, String> {
        Err("no serial port".into())
    }
    pub fn write(&mut self, _data: &[u8]) -> Result<(), String> {
        Err("no serial port".into())
    }
}

/// A COM port of Windows. (Written against the Win32 documentation and type-checked for
/// Windows, but not yet tried on a Windows computer.)
#[cfg(windows)]
pub struct Port {
    handle: windows::Handle,
    name: String,
    /// The read time-out set last, in ms (setting it costs a system call).
    wait_ms: u32,
}

#[cfg(windows)]
mod windows {
    //! The few calls of kernel32 that a serial port needs, declared here (no extra crate).
    use super::*;
    use std::ffi::c_void;

    pub type Handle = *mut c_void;

    #[repr(C)]
    #[derive(Default)]
    struct Dcb {
        dcb_length: u32,
        baud_rate: u32,
        /// fBinary, fParity, fOutxCtsFlow, … as bits.
        flags: u32,
        w_reserved: u16,
        xon_lim: u16,
        xoff_lim: u16,
        byte_size: u8,
        parity: u8,
        stop_bits: u8,
        xon_char: i8,
        xoff_char: i8,
        error_char: i8,
        eof_char: i8,
        evt_char: i8,
        w_reserved1: u16,
    }

    #[repr(C)]
    #[derive(Default)]
    struct CommTimeouts {
        read_interval: u32,
        read_total_multiplier: u32,
        read_total_constant: u32,
        write_total_multiplier: u32,
        write_total_constant: u32,
    }

    // the sizes of the Win32 structs
    const _: () = assert!(std::mem::size_of::<Dcb>() == 28 && std::mem::size_of::<CommTimeouts>() == 20);

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(name: *const u16, access: u32, share: u32, security: *mut c_void, disposition: u32, flags: u32, template: Handle) -> Handle;
        fn CloseHandle(h: Handle) -> i32;
        fn FlushFileBuffers(h: Handle) -> i32;
        fn GetCommState(h: Handle, dcb: *mut Dcb) -> i32;
        fn SetCommState(h: Handle, dcb: *const Dcb) -> i32;
        fn SetCommTimeouts(h: Handle, t: *const CommTimeouts) -> i32;
        fn PurgeComm(h: Handle, flags: u32) -> i32;
        fn ReadFile(h: Handle, buffer: *mut u8, n: u32, read: *mut u32, overlapped: *mut c_void) -> i32;
        fn WriteFile(h: Handle, buffer: *const u8, n: u32, written: *mut u32, overlapped: *mut c_void) -> i32;
        fn QueryDosDeviceW(name: *const u16, target: *mut u16, max: u32) -> u32;
    }

    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const OPEN_EXISTING: u32 = 3;
    const INVALID_HANDLE: Handle = -1isize as Handle;
    const FILE_NOT_FOUND: i32 = 2;
    const PATH_NOT_FOUND: i32 = 3;
    const ACCESS_DENIED: i32 = 5;
    const PURGE_TXCLEAR: u32 = 0x4;
    const PURGE_RXCLEAR: u32 = 0x8;
    /// fBinary, DTR_CONTROL_ENABLE and RTS_CONTROL_ENABLE; no flow control, no parity check.
    const FLAGS: u32 = 1 | (1 << 4) | (1 << 12);
    const MAXDWORD: u32 = u32::MAX;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// `COM3` as Windows wants it: `\\.\COM3` (needed from COM10 on).
    fn device(name: &str) -> String {
        if name.starts_with(r"\\") { name.to_string() } else { format!(r"\\.\{name}") }
    }

    /// The COM ports that exist, in order of their numbers.
    pub fn com_ports() -> Vec<String> {
        let mut buffer = vec![0u16; 1 << 16];
        // SAFETY: the buffer holds `len` u16s; with no name it is filled with all device names,
        // each ending in 0.
        let n = unsafe { QueryDosDeviceW(std::ptr::null(), buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
        let mut ports: Vec<(u32, String)> = buffer[..n.min(buffer.len())]
            .split(|c| *c == 0)
            .map(String::from_utf16_lossy)
            .filter_map(|s| s.strip_prefix("COM").and_then(|d| d.parse::<u32>().ok()).map(|k| (k, s.clone())))
            .collect();
        ports.sort();
        ports.dedup();
        ports.into_iter().map(|p| p.1).collect()
    }

    impl Port {
        pub fn open(name: &str, baud: u32) -> Result<Port, String> {
            let path = wide(&device(name));
            // SAFETY: `path` ends in 0; the handle is closed when `Port` is dropped.
            let handle = unsafe { CreateFileW(path.as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, std::ptr::null_mut(), OPEN_EXISTING, 0, std::ptr::null_mut()) };
            if handle == INVALID_HANDLE {
                let e = std::io::Error::last_os_error();
                return Err(match e.raw_os_error() {
                    Some(FILE_NOT_FOUND | PATH_NOT_FOUND) => format!("there is no serial port {name}: is the board connected?"),
                    Some(ACCESS_DENIED) => format!("{name} is in use by another program"),
                    _ => format!("{name}: {e}"),
                });
            }
            let port = Port { handle, name: name.to_string(), wait_ms: 0 };
            let fail = |what: &str| format!("{name}: {what}: {}", std::io::Error::last_os_error());
            let mut dcb = Dcb { dcb_length: std::mem::size_of::<Dcb>() as u32, ..Dcb::default() };
            // SAFETY: `dcb` is a DCB with its length set, as the calls want.
            unsafe {
                if GetCommState(handle, &mut dcb) == 0 {
                    return Err(format!("{name} is not a serial port"));
                }
                dcb.baud_rate = baud;
                dcb.flags = FLAGS;
                dcb.byte_size = 8;
                dcb.parity = 0;
                dcb.stop_bits = 0;
                if SetCommState(handle, &dcb) == 0 {
                    return Err(fail(&format!("cannot set {baud} bit/s")));
                }
                PurgeComm(handle, PURGE_RXCLEAR | PURGE_TXCLEAR);
            }
            Ok(port)
        }

        fn timeouts(&mut self, read_ms: u32) -> Result<(), String> {
            if self.wait_ms == read_ms && read_ms != 0 {
                return Ok(());
            }
            // a read returns what has arrived at once, or waits up to `read_ms` for the first byte
            let t = CommTimeouts { read_interval: MAXDWORD, read_total_multiplier: MAXDWORD, read_total_constant: read_ms.max(1), write_total_multiplier: 0, write_total_constant: 2000 };
            // SAFETY: a valid COMMTIMEOUTS.
            if unsafe { SetCommTimeouts(self.handle, &t) } == 0 {
                return Err(format!("{} was disconnected", self.name));
            }
            self.wait_ms = read_ms.max(1);
            Ok(())
        }

        /// What arrived; waits at most `wait` for it, and gives 0 if there is nothing.
        pub fn read(&mut self, buffer: &mut [u8], wait: Duration) -> Result<usize, String> {
            self.timeouts(wait.as_millis().clamp(1, u32::MAX as u128 - 1) as u32)?;
            let mut n = 0u32;
            // SAFETY: the buffer holds as many bytes as we say.
            if unsafe { ReadFile(self.handle, buffer.as_mut_ptr(), buffer.len().min(u32::MAX as usize) as u32, &mut n, std::ptr::null_mut()) } == 0 {
                return Err(format!("{} was disconnected", self.name));
            }
            Ok(n as usize)
        }

        pub fn write(&mut self, mut data: &[u8]) -> Result<(), String> {
            while !data.is_empty() {
                let mut n = 0u32;
                // SAFETY: as many bytes as `data` holds.
                if unsafe { WriteFile(self.handle, data.as_ptr(), data.len().min(u32::MAX as usize) as u32, &mut n, std::ptr::null_mut()) } == 0 {
                    return Err(format!("{} was disconnected", self.name));
                }
                if n == 0 {
                    // the write time-out of 2 s passed
                    return Err(format!("{} does not accept data", self.name));
                }
                data = &data[n as usize..];
            }
            Ok(())
        }
    }

    impl Drop for Port {
        fn drop(&mut self) {
            // SAFETY: the handle is ours and still open. The flush waits until the last bytes
            // (an output's safe value) are sent.
            unsafe {
                FlushFileBuffers(self.handle);
                CloseHandle(self.handle);
            }
        }
    }

    // SAFETY: the handle belongs to the Port alone and is used by one thread at a time.
    unsafe impl Send for Port {}
}

#[cfg(unix)]
pub struct Port {
    file: std::fs::File,
    name: String,
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::io::{ErrorKind, Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
    use std::time::Instant;

    fn check(result: libc::c_int) -> std::io::Result<()> {
        if result < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
    }

    /// The system's constant for a speed; on macOS it is the speed itself.
    fn speed(baud: u32) -> Option<libc::speed_t> {
        Some(match baud {
            9600 => libc::B9600,
            19200 => libc::B19200,
            38400 => libc::B38400,
            57600 => libc::B57600,
            115_200 => libc::B115200,
            230_400 => libc::B230400,
            #[cfg(target_os = "linux")]
            460_800 => libc::B460800,
            #[cfg(target_os = "linux")]
            921_600 => libc::B921600,
            _ => return None,
        })
    }

    impl Port {
        pub fn open(name: &str, baud: u32) -> Result<Port, String> {
            let explain = |e: std::io::Error| match e.kind() {
                ErrorKind::NotFound => format!("there is no serial port {name}: is the board connected?"),
                ErrorKind::PermissionDenied => format!("no permission to use {name} (on Linux, add your account to the group `dialout` and log in again)"),
                _ if e.raw_os_error() == Some(libc::EBUSY) => format!("{name} is in use by another program"),
                _ => format!("{name}: {e}"),
            };
            // do not open just any file
            if !std::fs::metadata(name).map_err(explain)?.file_type().is_char_device() {
                return Err(format!("{name} is not a serial port"));
            }
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK)
                .open(name)
                .map_err(explain)?;
            let fd = file.as_raw_fd();
            // SAFETY: `fd` is open for as long as `file` lives, and `t` is a plain C struct that
            // `tcgetattr` fills before it is used.
            unsafe {
                if libc::isatty(fd) != 1 {
                    return Err(format!("{name} is not a serial port"));
                }
                check(libc::ioctl(fd, libc::TIOCEXCL as _)).map_err(explain)?;
                let port = Port { file, name: name.to_string() };
                let mut t: libc::termios = std::mem::zeroed();
                check(libc::tcgetattr(fd, &mut t)).map_err(explain)?;
                libc::cfmakeraw(&mut t);
                t.c_cflag |= libc::CLOCAL | libc::CREAD;
                t.c_cflag &= !(libc::CSTOPB | libc::CRTSCTS);
                t.c_cc[libc::VMIN] = 1;
                t.c_cc[libc::VTIME] = 0;
                let known = speed(baud);
                check(libc::cfsetspeed(&mut t, known.unwrap_or(libc::B115200))).map_err(explain)?;
                check(libc::tcsetattr(fd, libc::TCSANOW, &t)).map_err(explain)?;
                if known.is_none() {
                    port.other_speed(baud).map_err(explain)?;
                }
                libc::tcflush(fd, libc::TCIOFLUSH);
                Ok(port)
            }
        }

        #[cfg(target_os = "macos")]
        fn other_speed(&self, baud: u32) -> std::io::Result<()> {
            const IOSSIOSPEED: libc::c_ulong = 0x8008_5402;
            let speed = baud as libc::speed_t;
            // SAFETY: the request reads one `speed_t`.
            check(unsafe { libc::ioctl(self.file.as_raw_fd(), IOSSIOSPEED, &speed) })
        }

        #[cfg(not(target_os = "macos"))]
        fn other_speed(&self, _baud: u32) -> std::io::Result<()> {
            Err(std::io::Error::new(ErrorKind::InvalidInput, "this speed is not possible"))
        }

        /// What arrived; waits at most `wait` for it, and gives 0 if there is nothing.
        pub fn read(&mut self, buffer: &mut [u8], wait: Duration) -> Result<usize, String> {
            if !self.ready(libc::POLLIN, wait) {
                return Ok(0);
            }
            match self.file.read(buffer) {
                Ok(0) => Err(format!("{} was disconnected", self.name)),
                Ok(n) => Ok(n),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => Ok(0),
                Err(_) => Err(format!("{} was disconnected", self.name)),
            }
        }

        pub fn write(&mut self, mut data: &[u8]) -> Result<(), String> {
            let start = Instant::now();
            while !data.is_empty() {
                match self.file.write(data) {
                    Ok(n) => data = &data[n..],
                    Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                        if start.elapsed() > Duration::from_secs(2) {
                            return Err(format!("{} does not accept data", self.name));
                        }
                        self.ready(libc::POLLOUT, Duration::from_millis(50));
                    }
                    Err(_) => return Err(format!("{} was disconnected", self.name)),
                }
            }
            Ok(())
        }

        fn ready(&self, events: libc::c_short, wait: Duration) -> bool {
            let mut p = libc::pollfd { fd: self.file.as_raw_fd(), events, revents: 0 };
            // SAFETY: `p` is one valid `pollfd`.
            unsafe { libc::poll(&mut p, 1, wait.as_millis() as libc::c_int) > 0 }
        }
    }

    impl Drop for Port {
        fn drop(&mut self) {
            // the last bytes (an output's safe value) go out before the port closes: without
            // waiting, closing a port opened with O_NONBLOCK can drop what is still queued
            let start = Instant::now();
            loop {
                let mut queued: libc::c_int = 0;
                // SAFETY: TIOCOUTQ writes one int.
                let ok = unsafe { libc::ioctl(self.file.as_raw_fd(), libc::TIOCOUTQ as _, &mut queued) } == 0;
                if !ok || queued <= 0 || start.elapsed() > Duration::from_secs(1) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            // SAFETY: the descriptor is still open here.
            unsafe { libc::ioctl(self.file.as_raw_fd(), libc::TIOCNXCL as _) };
        }
    }
}
