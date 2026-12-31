/* The kernel interfaces that the generated Raspberry Pi program uses, as far as it needs them. */
#undef open
#undef access
#undef ioctl
#undef write
#undef pwrite
#undef socket
#undef bind
#undef setsockopt
#undef if_nametoindex
#undef tcgetattr
#undef tcsetattr
#include <errno.h>
#include <fcntl.h>
#include <linux/can.h>
#include <linux/gpio.h>
#include <linux/i2c.h>
#include <linux/i2c-dev.h>
#include <linux/spi/spidev.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <termios.h>
#include <unistd.h>

int fake_pin[64];
char fake_duty[32] = "none";
static char names[256][96];      /* file descriptor -> PWM file */
static int pin_of[256];          /* file descriptor -> GPIO pin */
static char period[32], polarity[32], enable[32];
static int bus = -1;
int fake_wire = -1;               /* other end of the serial port */
int fake_edges = -1;              /* writes here become edges of the encoder */

static void at_end(void)
{
    printf("end: led %d duty %s period %s polarity %s enable %s\n", fake_pin[27], fake_duty, period, polarity, enable);
}

int fake_open(const char *path, int flags, ...)
{
    static int first = 1;
    int fd;
    (void)flags;
    if (first) { first = 0; atexit(at_end); }
    if (strncmp(path, "/dev/gpiochip", 13) == 0 && strcmp(path, "/dev/gpiochip1") != 0) { errno = ENOENT; return -1; }
    if (strcmp(path, "/dev/serial0") == 0) {
        int s[2];
        if (socketpair(AF_UNIX, SOCK_STREAM, 0, s) != 0) abort();
        fcntl(s[0], F_SETFL, O_NONBLOCK);
        fcntl(s[1], F_SETFL, O_NONBLOCK);
        fake_wire = s[1];
        names[s[0]][0] = names[s[1]][0] = '\0';
        return s[0];
    }
    fd = open("/dev/null", O_RDWR);
    if (fd < 0 || fd >= 256) abort();
    snprintf(names[fd], sizeof names[fd], "%s", path);
    return fd;
}

int fake_access(const char *path, int mode)
{
    (void)path; (void)mode;
    return 0;
}

static void store(int fd, const void *data, size_t n)
{
    const char *file = strrchr(names[fd], '/');
    char *to = !file ? NULL : !strcmp(file, "/duty_cycle") ? fake_duty : !strcmp(file, "/period") ? period
        : !strcmp(file, "/polarity") ? polarity : !strcmp(file, "/enable") ? enable : NULL;
    if (!to || n >= 32u || strncmp(names[fd], "/sys/class/pwm/pwmchip0/pwm0/", 29) != 0) abort();
    memcpy(to, data, n);
    to[n] = '\0';
}

ssize_t fake_write(int fd, const void *data, size_t n)
{
    if (fd >= 0 && fd < 256 && names[fd][0]) { store(fd, data, n); return (ssize_t)n; }
    return write(fd, data, n);
}

ssize_t fake_pwrite(int fd, const void *data, size_t n, off_t at)
{
    if (at != 0) abort();
    store(fd, data, n);
    return (ssize_t)n;
}

/* A device at I2C address 0x48 with 16-bit registers; SPI devices answer fake_spi_reply. */
unsigned fake_i2c_device = 0x48u;
static unsigned i2c_pointer;
static uint16_t i2c_regs[4] = { 16000u, 0u, 0x1234u, 0xABCDu };
static const uint8_t fake_spi_reply[] = { 0x00u, 0x02u, 0x9Au };

static int i2c_rdwr(struct i2c_rdwr_ioctl_data *d)
{
    uint32_t m;
    unsigned k;
    printf("i2c");
    for (m = 0; m < d->nmsgs; ++m) {
        struct i2c_msg *g = &d->msgs[m];
        printf(" %02X %c", g->addr, g->flags & I2C_M_RD ? 'r' : 'w');
        if (g->addr != fake_i2c_device) { printf(" no answer\n"); errno = ENXIO; return -1; }
        for (k = 0; k < g->len; ++k) {
            if (g->flags & I2C_M_RD) {
                const uint16_t r = i2c_regs[(i2c_pointer + k / 2u) & 3u];
                g->buf[k] = (uint8_t)(k & 1u ? r : r >> 8);
            } else {
                printf(" %02X", g->buf[k]);
                if (k == 0) i2c_pointer = g->buf[0];
                else if (k & 1u) i2c_regs[(i2c_pointer + (k - 1u) / 2u) & 3u] = (uint16_t)(g->buf[k] << 8);
                else i2c_regs[(i2c_pointer + (k - 1u) / 2u) & 3u] |= g->buf[k];
            }
        }
        if (g->flags & I2C_M_RD) printf("%u", (unsigned)g->len);
    }
    printf("\n");
    return 0;
}

int fake_ioctl(int fd, unsigned long request, ...)
{
    va_list ap;
    void *p;
    va_start(ap, request);
    p = va_arg(ap, void *);
    va_end(ap);
    if (request == I2C_RDWR) {
        if (strcmp(names[fd], "/dev/i2c-1") != 0) abort();
        return i2c_rdwr(p);
    } else if (request == SPI_IOC_WR_MODE) {
        printf("%s mode %u\n", names[fd], (unsigned)*(uint8_t *)p);
    } else if (request == SPI_IOC_WR_MAX_SPEED_HZ) {
        printf("%s speed %u\n", names[fd], (unsigned)*(uint32_t *)p);
    } else if (request == SPI_IOC_MESSAGE(1)) {
        const struct spi_ioc_transfer *t = p;
        const uint8_t *tx = (const uint8_t *)(uintptr_t)t->tx_buf;
        uint8_t *rx = (uint8_t *)(uintptr_t)t->rx_buf;
        uint32_t k;
        printf("%s %u Hz:", names[fd], (unsigned)t->speed_hz);
        for (k = 0; k < t->len; ++k) {
            printf(" %02X", tx ? tx[k] : 0u);
            if (rx) rx[k] = fake_spi_reply[k % 3u];
        }
        printf("\n");
    } else if (request == GPIO_GET_CHIPINFO_IOCTL) {
        strcpy(((struct gpiochip_info *)p)->label, "pinctrl-bcm2711");
    } else if (request == GPIO_V2_GET_LINE_IOCTL) {
        struct gpio_v2_line_request *r = p;
        if (r->num_lines == 2 || r->num_lines == 3) {  /* an encoder, with or without its index */
            int s[2];
            if (socketpair(AF_UNIX, SOCK_STREAM, 0, s) != 0) abort();
            r->fd = s[0];
            fake_edges = s[1];
            names[s[0]][0] = names[s[1]][0] = '\0';
            return 0;
        }
        if (r->num_lines != 1 || r->offsets[0] >= 64u) abort();
        if (r->offsets[0] == 17u && r->config.flags != (GPIO_V2_LINE_FLAG_INPUT | GPIO_V2_LINE_FLAG_BIAS_PULL_UP)) abort();
        r->fd = open("/dev/null", O_RDWR);
        if (r->fd < 0 || r->fd >= 256) abort();
        names[r->fd][0] = '\0';
        pin_of[r->fd] = (int)r->offsets[0];
        if (r->config.flags & GPIO_V2_LINE_FLAG_OUTPUT) fake_pin[r->offsets[0]] = (int)(r->config.attrs[0].attr.values & 1u);
    } else if (request == GPIO_V2_LINE_GET_VALUES_IOCTL) {
        ((struct gpio_v2_line_values *)p)->bits = (unsigned)fake_pin[pin_of[fd]];
    } else if (request == GPIO_V2_LINE_SET_VALUES_IOCTL) {
        fake_pin[pin_of[fd]] = (int)(((struct gpio_v2_line_values *)p)->bits & 1u);
    } else {
        abort();
    }
    return 0;
}

/* The CAN bus is a pair of connected sockets. */
int fake_socket(int domain, int type, int protocol)
{
    int s[2];
    (void)type; (void)protocol;
    if (domain != AF_CAN) { errno = EAFNOSUPPORT; return -1; }
    if (socketpair(AF_UNIX, SOCK_DGRAM, 0, s) != 0) abort();
    fcntl(s[0], F_SETFL, O_NONBLOCK);
    fcntl(s[1], F_SETFL, O_NONBLOCK);
    bus = s[1];
    names[s[0]][0] = '\0';  /* the number may have belonged to a closed file */
    return s[0];
}

int fake_bind(int fd, const struct sockaddr *a, socklen_t n)
{
    (void)fd; (void)a; (void)n;
    return 0;
}

int fake_setsockopt(int fd, int level, int name, const void *value, socklen_t n)
{
    (void)fd; (void)level; (void)name; (void)value;
    if (n != sizeof(struct can_filter)) abort();  /* one message to receive */
    return 0;
}

int fake_tcgetattr(int fd, struct termios *t)
{
    (void)fd;
    memset(t, 0, sizeof *t);
    return 0;
}

int fake_tcsetattr(int fd, int when, const struct termios *t)
{
    (void)fd; (void)when;
    if (cfgetospeed(t) != B115200 || (t->c_cflag & CSIZE) != CS8) abort();
    return 0;
}

unsigned fake_if_nametoindex(const char *name)
{
    return strcmp(name, "can0") == 0 ? 3u : 0u;
}

void fake_can_put(uint32_t id, unsigned n, const uint8_t *data);
void fake_can_put(uint32_t id, unsigned n, const uint8_t *data)
{
    struct can_frame f;
    memset(&f, 0, sizeof f);
    f.can_id = id;
    f.can_dlc = (uint8_t)n;
    memcpy(f.data, data, n);
    if (write(bus, &f, sizeof f) != (ssize_t)sizeof f) abort();
}

/* Prints the messages sent since the last call. */
void fake_can_print(void);
void fake_can_print(void)
{
    struct can_frame f;
    while (read(bus, &f, sizeof f) == (ssize_t)sizeof f) {
        int i;
        printf("can %08X %u", (unsigned)f.can_id, (unsigned)f.can_dlc);
        for (i = 0; i < f.can_dlc; ++i) printf(" %02X", f.data[i]);
    }
    printf("\n");
}
