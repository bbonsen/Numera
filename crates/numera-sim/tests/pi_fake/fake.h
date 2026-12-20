/* Included before every file of the generated Raspberry Pi program: sends its system calls to
 * fake.c. */
#define _GNU_SOURCE
#define open fake_open
#define access fake_access
#define ioctl fake_ioctl
#define write fake_write
#define pwrite fake_pwrite
#define socket fake_socket
#define bind fake_bind
#define setsockopt fake_setsockopt
#define if_nametoindex fake_if_nametoindex
#define tcgetattr fake_tcgetattr
#define tcsetattr fake_tcsetattr
#ifdef __APPLE__
#include "macos/compat.h"
#endif
