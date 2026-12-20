/* The part of Linux's SPI interface that the generated program uses. */
#ifndef FAKE_LINUX_SPIDEV_H
#define FAKE_LINUX_SPIDEV_H
#include <stdint.h>
struct spi_ioc_transfer { uint64_t tx_buf, rx_buf; uint32_t len, speed_hz; uint16_t delay_usecs; uint8_t bits_per_word, cs_change, tx_nbits, rx_nbits, word_delay_usecs, pad; };
#define SPI_IOC_WR_MODE 0x40016B01ul
#define SPI_IOC_WR_MAX_SPEED_HZ 0x40046B04ul
#define SPI_IOC_MESSAGE(n) (0x40006B00ul + 0x200000ul * (n))
#endif
