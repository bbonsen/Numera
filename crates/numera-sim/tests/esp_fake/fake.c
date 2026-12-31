/* ESP-IDF stand-ins for tests on a computer: they print what the drivers would do on the chip,
 * and the test sets the pins, the converter, the encoders and what arrives. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "esp_idf.h"

int fake_pins[40];
int fake_adc = 2048;
int fake_count[8];
const char *fake_uart_in = "";
unsigned fake_i2c_device = 0x48u;
uint32_t fake_pending;

esp_err_t fake_check(esp_err_t e, const char *what)
{
    if (e != ESP_OK) {
        printf("failed: %s\n", what);
        exit(1);
    }
    return e;
}

/* FreeRTOS: the test runs the step itself. */
static gptimer_alarm_cb_t alarm_callback;
static int task_made;
BaseType_t xTaskCreatePinnedToCore(void (*code)(void *), const char *name, uint32_t stack, void *context, unsigned priority, TaskHandle_t *task, BaseType_t core)
{
    (void)code; (void)context;
    printf("task %s %u bytes priority %u core %d\n", name, (unsigned)stack, priority, core);
    *task = &task_made;
    return pdTRUE;
}
void vTaskDelay(TickType_t ticks) { (void)ticks; }
uint32_t ulTaskNotifyTake(BaseType_t clear, TickType_t wait)
{
    const uint32_t n = fake_pending;
    (void)wait;
    if (clear) fake_pending = 0;
    return n;
}
uint32_t ulTaskNotifyValueClear(TaskHandle_t task, uint32_t bits)
{
    const uint32_t n = fake_pending;
    (void)task;
    fake_pending &= ~bits;
    return n;
}
void vTaskNotifyGiveFromISR(TaskHandle_t task, BaseType_t *woken)
{
    (void)task;
    ++fake_pending;
    *woken = pdTRUE;
}
void fake_alarm(void)
{
    const gptimer_alarm_event_data_t event = { 0, 0 };
    alarm_callback(NULL, &event, NULL);
}

esp_err_t esp_register_shutdown_handler(shutdown_handler_t handler) { (void)handler; return ESP_OK; }
esp_err_t esp_task_wdt_add(TaskHandle_t task) { (void)task; return ESP_OK; }
esp_err_t esp_task_wdt_reset(void) { return ESP_OK; }

/* GPIO */
static int out[40];
esp_err_t gpio_reset_pin(gpio_num_t pin) { out[pin] = 0; return ESP_OK; }
esp_err_t gpio_set_direction(gpio_num_t pin, gpio_mode_t mode)
{
    out[pin] = mode == GPIO_MODE_OUTPUT;
    if (out[pin]) printf("pin %d output %d\n", pin, fake_pins[pin]);
    return ESP_OK;
}
esp_err_t gpio_set_pull_mode(gpio_num_t pin, gpio_pull_mode_t pull)
{
    printf("pin %d pull %s\n", pin, pull == GPIO_PULLUP_ONLY ? "up" : pull == GPIO_PULLDOWN_ONLY ? "down" : "none");
    return ESP_OK;
}
esp_err_t gpio_set_level(gpio_num_t pin, uint32_t level) { fake_pins[pin] = (int)level; return ESP_OK; }
int gpio_get_level(gpio_num_t pin) { return fake_pins[pin]; }
static gpio_isr_t isr[40];
static void *isr_context[40];
esp_err_t gpio_set_intr_type(gpio_num_t pin, gpio_int_type_t type) { printf("pin %d interrupt %d\n", pin, (int)type); return ESP_OK; }
esp_err_t gpio_install_isr_service(int flags) { printf("isr service %d\n", flags); return ESP_OK; }
esp_err_t gpio_isr_handler_add(gpio_num_t pin, gpio_isr_t handler, void *context) { isr[pin] = handler; isr_context[pin] = context; return ESP_OK; }
static int in_interrupt;  /* the pulse counter is not read from an interrupt */
void fake_gpio_interrupt(gpio_num_t pin) { in_interrupt = 1; if (isr[pin]) isr[pin](isr_context[pin]); in_interrupt = 0; }

/* GPTimer */
static int timer_made;
esp_err_t gptimer_new_timer(const gptimer_config_t *config, gptimer_handle_t *timer)
{
    printf("timer %u Hz\n", (unsigned)config->resolution_hz);
    *timer = (gptimer_handle_t)&timer_made;
    return ESP_OK;
}
esp_err_t gptimer_register_event_callbacks(gptimer_handle_t timer, const gptimer_event_callbacks_t *callbacks, void *context)
{
    (void)timer; (void)context;
    alarm_callback = callbacks->on_alarm;
    return ESP_OK;
}
esp_err_t gptimer_enable(gptimer_handle_t timer) { (void)timer; return ESP_OK; }
esp_err_t gptimer_set_alarm_action(gptimer_handle_t timer, const gptimer_alarm_config_t *alarm)
{
    (void)timer;
    printf("alarm every %u reload %u\n", (unsigned)alarm->alarm_count, (unsigned)alarm->flags.auto_reload_on_alarm);
    return ESP_OK;
}
esp_err_t gptimer_start(gptimer_handle_t timer) { (void)timer; return ESP_OK; }

/* ADC: calibrated as if 3.3 V were the top */
static int adc_made, cali_made;
esp_err_t adc_oneshot_new_unit(const adc_oneshot_unit_init_cfg_t *config, adc_oneshot_unit_handle_t *unit)
{
    (void)config;
    *unit = (adc_oneshot_unit_handle_t)&adc_made;
    return ESP_OK;
}
esp_err_t adc_oneshot_config_channel(adc_oneshot_unit_handle_t unit, adc_channel_t channel, const adc_oneshot_chan_cfg_t *config)
{
    (void)unit;
    printf("adc channel %d atten %d bits %d\n", (int)channel, (int)config->atten, (int)config->bitwidth);
    return ESP_OK;
}
esp_err_t adc_oneshot_read(adc_oneshot_unit_handle_t unit, adc_channel_t channel, int *raw)
{
    (void)unit; (void)channel;
    *raw = fake_adc;
    return ESP_OK;
}
esp_err_t adc_cali_create_scheme_line_fitting(const adc_cali_line_fitting_config_t *config, adc_cali_handle_t *handle)
{
    (void)config;
    *handle = (adc_cali_handle_t)&cali_made;
    return ESP_OK;
}
esp_err_t adc_cali_raw_to_voltage(adc_cali_handle_t handle, int raw, int *mv)
{
    (void)handle;
    *mv = raw * 3300 / 4095;
    return ESP_OK;
}

/* LEDC */
esp_err_t ledc_timer_config(const ledc_timer_config_t *c)
{
    printf("ledc timer %d %u Hz %d bits\n", (int)c->timer_num, (unsigned)c->freq_hz, (int)c->duty_resolution);
    return ESP_OK;
}
esp_err_t ledc_channel_config(const ledc_channel_config_t *c)
{
    printf("ledc channel %d timer %d pin %d inverted %u\n", (int)c->channel, (int)c->timer_sel, c->gpio_num, (unsigned)c->flags.output_invert);
    return ESP_OK;
}
static uint32_t duties[8];
esp_err_t ledc_set_duty(ledc_mode_t mode, ledc_channel_t channel, uint32_t duty) { (void)mode; duties[channel] = duty; return ESP_OK; }
esp_err_t ledc_update_duty(ledc_mode_t mode, ledc_channel_t channel)
{
    (void)mode;
    printf("duty %d %u\n", (int)channel, (unsigned)duties[channel]);
    return ESP_OK;
}

/* PCNT */
static int units, channels;
static int unit_ids[8];
esp_err_t pcnt_new_unit(const pcnt_unit_config_t *config, pcnt_unit_handle_t *unit)
{
    printf("pcnt %d..%d accumulate %u\n", config->low_limit, config->high_limit, (unsigned)config->flags.accum_count);
    unit_ids[units] = units;
    *unit = (pcnt_unit_handle_t)&unit_ids[units++];
    return ESP_OK;
}
esp_err_t pcnt_unit_set_glitch_filter(pcnt_unit_handle_t unit, const pcnt_glitch_filter_config_t *config) { (void)unit; (void)config; return ESP_OK; }
esp_err_t pcnt_new_channel(pcnt_unit_handle_t unit, const pcnt_chan_config_t *config, pcnt_channel_handle_t *channel)
{
    (void)unit;
    printf("pcnt channel edge %d level %d\n", config->edge_gpio_num, config->level_gpio_num);
    *channel = (pcnt_channel_handle_t)&channels;
    return ESP_OK;
}
esp_err_t pcnt_channel_set_edge_action(pcnt_channel_handle_t channel, pcnt_channel_edge_action_t rising, pcnt_channel_edge_action_t falling) { (void)channel; (void)rising; (void)falling; return ESP_OK; }
esp_err_t pcnt_channel_set_level_action(pcnt_channel_handle_t channel, pcnt_channel_level_action_t high, pcnt_channel_level_action_t low) { (void)channel; (void)high; (void)low; return ESP_OK; }
esp_err_t pcnt_unit_add_watch_point(pcnt_unit_handle_t unit, int value) { (void)unit; (void)value; return ESP_OK; }
esp_err_t pcnt_unit_enable(pcnt_unit_handle_t unit) { (void)unit; return ESP_OK; }
esp_err_t pcnt_unit_clear_count(pcnt_unit_handle_t unit) { fake_count[*(int *)unit] = 0; return ESP_OK; }
esp_err_t pcnt_unit_start(pcnt_unit_handle_t unit) { (void)unit; return ESP_OK; }
esp_err_t pcnt_unit_get_count(pcnt_unit_handle_t unit, int *value)
{
    if (in_interrupt) printf("pcnt read in an interrupt\n");
    *value = fake_count[*(int *)unit];
    return ESP_OK;
}

/* TWAI: one message waits at most */
static twai_message_t arrived;
static int has_arrived;
static twai_status_info_t can_status = { TWAI_STATE_RUNNING, 0, 0, 0, 0, 0, 0, 0, 0, 0 };
void fake_can_arrive(uint32_t id, uint32_t flags, unsigned n, const uint8_t *data)
{
    memset(&arrived, 0, sizeof arrived);
    arrived.identifier = id;
    arrived.flags = flags;
    arrived.data_length_code = (uint8_t)n;
    memcpy(arrived.data, data, n);
    has_arrived = 1;
}
esp_err_t twai_driver_install(const twai_general_config_t *g, const twai_timing_config_t *t, const twai_filter_config_t *f)
{
    printf("twai tx %d rx %d mode %d %u bit/s queue %u all %d\n", g->tx_io, g->rx_io, (int)g->mode, (unsigned)t->bitrate, (unsigned)g->rx_queue_len, f->acceptance_mask == 0xFFFFFFFFu);
    return ESP_OK;
}
esp_err_t twai_start(void) { can_status.state = TWAI_STATE_RUNNING; return ESP_OK; }
esp_err_t twai_receive(twai_message_t *message, TickType_t wait)
{
    (void)wait;
    if (!has_arrived) return ESP_FAIL;
    *message = arrived;
    has_arrived = 0;
    return ESP_OK;
}
esp_err_t twai_transmit(const twai_message_t *m, TickType_t wait)
{
    unsigned k;
    (void)wait;
    printf("can %X flags %u:", (unsigned)m->identifier, (unsigned)m->flags);
    for (k = 0; k < m->data_length_code; ++k) printf(" %02X", m->data[k]);
    printf("\n");
    return ESP_OK;
}
esp_err_t twai_get_status_info(twai_status_info_t *status) { *status = can_status; return ESP_OK; }
esp_err_t twai_initiate_recovery(void) { can_status.state = TWAI_STATE_STOPPED; printf("can recovery\n"); return ESP_OK; }

/* UART */
esp_err_t uart_driver_install(uart_port_t port, int rx_size, int tx_size, int queue_size, void *queue, int flags)
{
    (void)rx_size; (void)tx_size; (void)queue_size; (void)queue; (void)flags;
    printf("uart %d\n", port);
    return ESP_OK;
}
esp_err_t uart_param_config(uart_port_t port, const uart_config_t *config) { (void)port; printf("baud %d\n", config->baud_rate); return ESP_OK; }
esp_err_t uart_set_pin(uart_port_t port, int tx, int rx, int rts, int cts) { (void)port; (void)rts; (void)cts; printf("uart tx %d rx %d\n", tx, rx); return ESP_OK; }
int uart_read_bytes(uart_port_t port, void *buffer, uint32_t length, TickType_t wait)
{
    uint32_t n = 0;
    (void)port; (void)wait;
    while (n < length && fake_uart_in[n]) ++n;
    memcpy(buffer, fake_uart_in, n);
    fake_uart_in += n;
    return (int)n;
}
int uart_write_bytes(uart_port_t port, const void *data, size_t size)
{
    (void)port;
    fwrite(data, 1, size, stdout);
    return (int)size;
}
esp_err_t uart_get_tx_buffer_free_size(uart_port_t port, size_t *size) { (void)port; *size = 1024; return ESP_OK; }

/* I²C: a device with four 16-bit registers, as on the other boards' tests */
static uint16_t i2c_regs[4] = { 16000u, 0u, 0x1234u, 0xABCDu };
static unsigned i2c_pointer;
static uint16_t i2c_addresses[8];
static int n_i2c;
esp_err_t i2c_new_master_bus(const i2c_master_bus_config_t *c, i2c_master_bus_handle_t *bus)
{
    printf("i2c scl %d sda %d pull-up %u\n", c->scl_io_num, c->sda_io_num, (unsigned)c->flags.enable_internal_pullup);
    *bus = (i2c_master_bus_handle_t)&n_i2c;
    return ESP_OK;
}
esp_err_t i2c_master_bus_add_device(i2c_master_bus_handle_t bus, const i2c_device_config_t *c, i2c_master_dev_handle_t *device)
{
    (void)bus;
    printf("i2c device %02X %u bit/s\n", c->device_address, (unsigned)c->scl_speed_hz);
    i2c_addresses[n_i2c] = c->device_address;
    *device = (i2c_master_dev_handle_t)&i2c_addresses[n_i2c++];
    return ESP_OK;
}
static esp_err_t i2c_do(i2c_master_dev_handle_t device, const uint8_t *out, size_t n_out, uint8_t *in, size_t n_in)
{
    const unsigned address = *(uint16_t *)device;
    size_t k;
    printf("i2c %02X", address);
    if (address != fake_i2c_device) {
        printf(" no answer\n");
        return ESP_FAIL;
    }
    if (n_out) printf(" w");
    for (k = 0; k < n_out; ++k) {
        printf(" %02X", out[k]);
        if (k == 0) i2c_pointer = out[0];
        else if (k & 1) i2c_regs[(i2c_pointer + (k - 1) / 2) & 3u] = (uint16_t)(out[k] << 8);
        else i2c_regs[(i2c_pointer + (k - 1) / 2) & 3u] |= out[k];
    }
    if (n_in) printf("%s r %u", n_out ? " |" : "", (unsigned)n_in);
    for (k = 0; k < n_in; ++k) {
        const uint16_t r = i2c_regs[(i2c_pointer + k / 2) & 3u];
        in[k] = (uint8_t)(k & 1 ? r : r >> 8);
    }
    printf("\n");
    return ESP_OK;
}
esp_err_t i2c_master_transmit(i2c_master_dev_handle_t d, const uint8_t *out, size_t n, int timeout_ms) { (void)timeout_ms; return i2c_do(d, out, n, NULL, 0); }
esp_err_t i2c_master_receive(i2c_master_dev_handle_t d, uint8_t *in, size_t n, int timeout_ms) { (void)timeout_ms; return i2c_do(d, NULL, 0, in, n); }
esp_err_t i2c_master_transmit_receive(i2c_master_dev_handle_t d, const uint8_t *out, size_t n_out, uint8_t *in, size_t n_in, int timeout_ms)
{
    (void)timeout_ms;
    return i2c_do(d, out, n_out, in, n_in);
}

/* SPI: the device answers 00 02 9A */
static int spi_cs[4], n_spi;
esp_err_t spi_bus_initialize(spi_host_device_t host, const spi_bus_config_t *c, int dma)
{
    printf("spi host %d sck %d miso %d mosi %d dma %d\n", (int)host, c->sclk_io_num, c->miso_io_num, c->mosi_io_num, dma);
    return ESP_OK;
}
esp_err_t spi_bus_add_device(spi_host_device_t host, const spi_device_interface_config_t *c, spi_device_handle_t *device)
{
    (void)host;
    printf("spi device cs %d mode %u %d Hz\n", c->spics_io_num, (unsigned)c->mode, c->clock_speed_hz);
    spi_cs[n_spi] = c->spics_io_num;
    *device = (spi_device_handle_t)&spi_cs[n_spi++];
    return ESP_OK;
}
esp_err_t spi_device_polling_transmit(spi_device_handle_t device, spi_transaction_t *t)
{
    static const uint8_t reply[] = { 0x00u, 0x02u, 0x9Au };
    const uint8_t *out = t->tx_buffer;
    uint8_t *in = t->rx_buffer;
    size_t k;
    printf("spi cs %d:", *(int *)device);
    for (k = 0; k < t->length / 8u; ++k) {
        printf(" %02X", out[k]);
        if (in) in[k] = reply[k % 3u];
    }
    printf("\n");
    return ESP_OK;
}
