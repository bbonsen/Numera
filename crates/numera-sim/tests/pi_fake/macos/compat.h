/* What macOS lacks of Linux's C library. */
#include <errno.h>
#include <sched.h>
#include <sys/socket.h>
#include <time.h>
#define SOCK_CLOEXEC 0
#define SOCK_NONBLOCK 0
#ifndef MSG_NOSIGNAL
#define MSG_NOSIGNAL 0
#endif
#define TIMER_ABSTIME 1
#define AF_CAN 29
#define PF_CAN AF_CAN
__attribute__((unused)) static int sched_setscheduler(int pid, int policy, const struct sched_param *p)
{
    (void)pid; (void)policy; (void)p;
    errno = EPERM;
    return -1;
}
__attribute__((unused)) static int clock_nanosleep(clockid_t clock, int flags, const struct timespec *until, struct timespec *left)
{
    struct timespec now, d;
    (void)flags;
    clock_gettime(clock, &now);
    d.tv_sec = until->tv_sec - now.tv_sec;
    d.tv_nsec = until->tv_nsec - now.tv_nsec;
    if (d.tv_nsec < 0) { d.tv_nsec += 1000000000L; --d.tv_sec; }
    if (d.tv_sec < 0) return 0;
    return nanosleep(&d, left) == 0 ? 0 : errno;
}
