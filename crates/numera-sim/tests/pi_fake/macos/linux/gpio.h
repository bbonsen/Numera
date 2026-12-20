/* The part of Linux's GPIO interface (version 2) that the generated program uses. */
#include <stdint.h>
struct gpiochip_info { char name[32], label[32]; uint32_t lines; };
struct gpio_v2_line_values { uint64_t bits, mask; };
struct gpio_v2_line_attribute { uint32_t id, padding; uint64_t values; };
struct gpio_v2_line_config_attribute { struct gpio_v2_line_attribute attr; uint64_t mask; };
struct gpio_v2_line_config { uint64_t flags; uint32_t num_attrs, padding[5]; struct gpio_v2_line_config_attribute attrs[10]; };
struct gpio_v2_line_request { uint32_t offsets[64]; char consumer[32]; struct gpio_v2_line_config config; uint32_t num_lines, event_buffer_size, padding[5]; int32_t fd; };
struct gpio_v2_line_event { uint64_t timestamp_ns; uint32_t id, offset, seqno, line_seqno, padding[6]; };
#define GPIO_V2_LINE_EVENT_RISING_EDGE 1
#define GPIO_V2_LINE_EVENT_FALLING_EDGE 2
#define GPIO_V2_LINE_FLAG_EDGE_RISING (1ull << 4)
#define GPIO_V2_LINE_FLAG_EDGE_FALLING (1ull << 5)
#define GPIO_V2_LINE_ATTR_ID_OUTPUT_VALUES 2
#define GPIO_V2_LINE_FLAG_INPUT (1ull << 2)
#define GPIO_V2_LINE_FLAG_OUTPUT (1ull << 3)
#define GPIO_V2_LINE_FLAG_BIAS_PULL_UP (1ull << 8)
#define GPIO_V2_LINE_FLAG_BIAS_PULL_DOWN (1ull << 9)
#define GPIO_V2_LINE_FLAG_BIAS_DISABLED (1ull << 10)
#define GPIO_GET_CHIPINFO_IOCTL 1ul
#define GPIO_V2_GET_LINE_IOCTL 2ul
#define GPIO_V2_LINE_GET_VALUES_IOCTL 3ul
#define GPIO_V2_LINE_SET_VALUES_IOCTL 4ul
