//! Serial ports of this computer: 8 data bits, no parity, 1 stop bit. Live tuning also reaches
//! programs on desktop computers over UDP ([`Channel`]).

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
    found.into_iter().map(|p| p.1).collect()
}

#[cfg(not(unix))]
pub struct Port;

#[cfg(not(unix))]
impl Port {
    pub fn open(_name: &str, _baud: u32) -> Result<Port, String> {
        Err("live tuning over a serial port is not available on Windows yet; programs for a desktop computer answer on udp://127.0.0.1:17725".into())
    }
    pub fn read(&mut self, _buffer: &mut [u8], _wait: Duration) -> Result<usize, String> {
        Err("no serial port".into())
    }
    pub fn write(&mut self, _data: &[u8]) -> Result<(), String> {
        Err("no serial port".into())
    }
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
            // SAFETY: the descriptor is still open here.
            unsafe { libc::ioctl(self.file.as_raw_fd(), libc::TIOCNXCL as _) };
        }
    }
}
