/* The part of Linux's I2C interface that the generated program uses. */
#ifndef FAKE_LINUX_I2C_H
#define FAKE_LINUX_I2C_H
#include <stdint.h>
#define I2C_M_RD 0x0001
struct i2c_msg { uint16_t addr, flags, len; uint8_t *buf; };
#endif
