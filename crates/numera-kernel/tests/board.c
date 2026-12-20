/* A board for tests: runs a generated model with live tuning in real time on this computer,
 * with a pseudo terminal as its serial port.
 *
 * usage: board [DAMAGE]   every DAMAGE-th character to the computer is lost
 *
 * Prints the name of the port. On its standard input, `r` restarts the program as a reset of
 * the board does; the end of the input stops it. */
#define _DARWIN_C_SOURCE
#define _GNU_SOURCE
#include "serial.h"
#include "tuning.h"
#include MODEL_H
#include <fcntl.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

volatile uint32_t serial_lost;
static int port;
static unsigned long damage, sent;

int serial_read(void)
{
    unsigned char c;
    return read(port, &c, 1) == 1 ? c : -1;
}

void serial_write(const char *text, unsigned n)
{
    unsigned k;
    for (k = 0; k < n; ++k) {
        if (damage && ++sent % damage == 0) continue;
        if (write(port, text + k, 1) != 1) ++serial_lost;
    }
}

int main(int argc, char **argv)
{
    const char *given = getenv("BOARD_PORT");
    struct timespec next;
    if (argc > 1) damage = strtoul(argv[1], NULL, 10);
    if (given) {
        port = atoi(given);  /* after a restart */
    } else {
        struct termios t;
        char text[16];
        int other;
        port = posix_openpt(O_RDWR | O_NOCTTY);
        if (port < 0 || grantpt(port) != 0 || unlockpt(port) != 0) return 1;
        /* stays open, so the port survives when the computer disconnects */
        other = open(ptsname(port), O_RDWR | O_NOCTTY);
        if (other < 0 || tcgetattr(other, &t) != 0) return 1;
        cfmakeraw(&t);
        tcsetattr(other, TCSANOW, &t);
        fcntl(port, F_SETFL, O_NONBLOCK);
        printf("%s\n", ptsname(port));
        fflush(stdout);
        snprintf(text, sizeof text, "%d", port);
        setenv("BOARD_PORT", text, 1);
    }
    MODEL(init)();
    clock_gettime(CLOCK_MONOTONIC, &next);
    for (;;) {
        struct pollfd in = { 0, POLLIN, 0 };
        struct timespec now;
        tuning_receive();
        MODEL(step)();
        tuning_send();
        if (poll(&in, 1, 0) > 0) {
            char c;
            if (read(0, &c, 1) != 1) return 0;
            if (c == 'r') execv(argv[0], argv);
        }
        next.tv_nsec += 1000000L;
        if (next.tv_nsec >= 1000000000L) next.tv_nsec -= 1000000000L, ++next.tv_sec;
        clock_gettime(CLOCK_MONOTONIC, &now);
        now.tv_nsec = next.tv_nsec - now.tv_nsec + (next.tv_sec - now.tv_sec) * 1000000000L;
        now.tv_sec = 0;
        if (now.tv_nsec > 0) nanosleep(&now, NULL);
    }
}
