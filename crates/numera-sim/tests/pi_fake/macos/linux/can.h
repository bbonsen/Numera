/* The part of Linux's CAN interface that the generated program uses. */
#ifndef FAKE_LINUX_CAN_H
#define FAKE_LINUX_CAN_H
#include <stdint.h>
#define CAN_EFF_FLAG 0x80000000u
#define CAN_RTR_FLAG 0x40000000u
#define CAN_SFF_MASK 0x7FFu
#define CAN_EFF_MASK 0x1FFFFFFFu
#define CAN_RAW 1
struct can_frame { uint32_t can_id; uint8_t can_dlc, pad[3]; uint8_t data[8]; };
struct canfd_frame { uint32_t can_id; uint8_t len, flags, res0, res1; uint8_t data[64]; };
#define CAN_MTU (sizeof(struct can_frame))
#define CANFD_MTU (sizeof(struct canfd_frame))
#define CANFD_BRS 0x01
#define CANFD_FDF 0x04
struct can_filter { uint32_t can_id, can_mask; };
struct sockaddr_can { uint16_t can_family; int can_ifindex; uint32_t rx, tx; };
#endif
