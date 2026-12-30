// rdil on a Raspberry Pi Pico 2 (RP2350): the board's half, in C on the Pico SDK.
//
// The app is a Rust static library with one entry, rdil_main() (an app's firmware.rs);
// this file is everything under it: the chip brought up, an ST7789 panel on SPI taken in
// bands, three buttons, the clock -- and the dozen functions Rust's standard library asks
// of the platform it was built for (README.md says which, and why that one).
//
// The pins and the panel are DIL's dil_board_pico.cpp's, under the same names:
//
//   DIL_PICO_SPI        spi0     DIL_PICO_PIN_SCK   18    DIL_PICO_PIN_MOSI 19
//   DIL_PICO_PIN_CS     17       DIL_PICO_PIN_DC    20    DIL_PICO_PIN_RST  21
//   DIL_PICO_PIN_BL     22 (the backlight, driven high; -1 for none)
//   DIL_PICO_WIDTH 320  DIL_PICO_HEIGHT 240  (landscape: MADCTL 0x60)
//   DIL_PICO_PIN_UP 2   DIL_PICO_PIN_DOWN 3  DIL_PICO_PIN_OK 4   (buttons to ground)
//
// Built, and never run, by whoever wrote it: there was no board.

#include "hardware/gpio.h"
#include "hardware/spi.h"
#include "pico/stdlib.h"
#include "pico/time.h"

#include <malloc.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifndef DIL_PICO_SPI
#define DIL_PICO_SPI spi0
#endif
#ifndef DIL_PICO_PIN_SCK
#define DIL_PICO_PIN_SCK 18
#endif
#ifndef DIL_PICO_PIN_MOSI
#define DIL_PICO_PIN_MOSI 19
#endif
#ifndef DIL_PICO_PIN_CS
#define DIL_PICO_PIN_CS 17
#endif
#ifndef DIL_PICO_PIN_DC
#define DIL_PICO_PIN_DC 20
#endif
#ifndef DIL_PICO_PIN_RST
#define DIL_PICO_PIN_RST 21
#endif
#ifndef DIL_PICO_PIN_BL
#define DIL_PICO_PIN_BL 22
#endif
#ifndef DIL_PICO_WIDTH
#define DIL_PICO_WIDTH 320
#endif
#ifndef DIL_PICO_HEIGHT
#define DIL_PICO_HEIGHT 240
#endif
#ifndef DIL_PICO_BAUD
#define DIL_PICO_BAUD 62500000
#endif
#ifndef DIL_PICO_BAND_ROWS
#define DIL_PICO_BAND_ROWS 20
#endif
#ifndef DIL_PICO_LAYER_BUDGET
#define DIL_PICO_LAYER_BUDGET (96 * 1024)
#endif
#ifndef DIL_PICO_PIN_UP
#define DIL_PICO_PIN_UP 2
#endif
#ifndef DIL_PICO_PIN_DOWN
#define DIL_PICO_PIN_DOWN 3
#endif
#ifndef DIL_PICO_PIN_OK
#define DIL_PICO_PIN_OK 4
#endif

// rdil-core's key codes (keys/codes.rs): Up, Down, Return.
#define RDIL_KEY_UP 0x01000013
#define RDIL_KEY_DOWN 0x01000015
#define RDIL_KEY_RETURN 0x01000004

int rdil_main(void);

//---- the panel ---------------------------------------------------------------

static void command(uint8_t cmd, const uint8_t* data, size_t n)
{
    gpio_put(DIL_PICO_PIN_CS, 0);
    gpio_put(DIL_PICO_PIN_DC, 0);
    spi_write_blocking(DIL_PICO_SPI, &cmd, 1);
    if (n)
    {
        gpio_put(DIL_PICO_PIN_DC, 1);
        spi_write_blocking(DIL_PICO_SPI, data, n);
    }
    gpio_put(DIL_PICO_PIN_CS, 1);
}

static void command1(uint8_t cmd, uint8_t arg) { command(cmd, &arg, 1); }

int rdil_board_begin(int32_t* width, int32_t* height, int32_t* band_rows, uint32_t* layer_budget)
{
    spi_init(DIL_PICO_SPI, DIL_PICO_BAUD);
    gpio_set_function(DIL_PICO_PIN_SCK, GPIO_FUNC_SPI);
    gpio_set_function(DIL_PICO_PIN_MOSI, GPIO_FUNC_SPI);
    const int out[3] = { DIL_PICO_PIN_CS, DIL_PICO_PIN_DC, DIL_PICO_PIN_RST };
    for (int i = 0; i < 3; ++i)
    {
        gpio_init((uint)out[i]);
        gpio_set_dir((uint)out[i], GPIO_OUT);
        gpio_put((uint)out[i], 1);
    }
    const int in[3] = { DIL_PICO_PIN_UP, DIL_PICO_PIN_DOWN, DIL_PICO_PIN_OK };
    for (int i = 0; i < 3; ++i)
    {
        gpio_init((uint)in[i]);
        gpio_set_dir((uint)in[i], GPIO_IN);
        gpio_pull_up((uint)in[i]);
    }

    // The ST7789: a reset, out of sleep, 16 bits a pixel, landscape, on.
    gpio_put(DIL_PICO_PIN_RST, 0);
    sleep_ms(20);
    gpio_put(DIL_PICO_PIN_RST, 1);
    sleep_ms(120);
    command(0x01, NULL, 0);   // SWRESET
    sleep_ms(150);
    command(0x11, NULL, 0);   // SLPOUT
    sleep_ms(120);
    command1(0x3A, 0x55);     // COLMOD: RGB565
    command1(0x36, 0x60);     // MADCTL: landscape
    command(0x21, NULL, 0);   // INVON: most ST7789 modules want it
    command(0x13, NULL, 0);   // NORON
    command(0x29, NULL, 0);   // DISPON
    sleep_ms(20);
#if DIL_PICO_PIN_BL >= 0
    gpio_init(DIL_PICO_PIN_BL);
    gpio_set_dir(DIL_PICO_PIN_BL, GPIO_OUT);
    gpio_put(DIL_PICO_PIN_BL, 1);
#endif

    *width        = DIL_PICO_WIDTH;
    *height       = DIL_PICO_HEIGHT;
    *band_rows    = DIL_PICO_BAND_ROWS;
    *layer_budget = DIL_PICO_LAYER_BUDGET;
    return 1;
}

// A band to the panel: its window, then its pixels. The panel takes the high byte of a
// pixel first and the renderer wrote the machine's (low first), so each row goes out
// through a small buffer, swapped.
void rdil_board_flush(int32_t x, int32_t y, int32_t w, int32_t h, const uint8_t* pixels)
{
    const uint8_t ca[4] = { (uint8_t)(x >> 8), (uint8_t)x, (uint8_t)((x + w - 1) >> 8), (uint8_t)(x + w - 1) };
    const uint8_t ra[4] = { (uint8_t)(y >> 8), (uint8_t)y, (uint8_t)((y + h - 1) >> 8), (uint8_t)(y + h - 1) };
    command(0x2A, ca, 4);   // CASET
    command(0x2B, ra, 4);   // RASET
    const uint8_t ramwr = 0x2C;
    gpio_put(DIL_PICO_PIN_CS, 0);
    gpio_put(DIL_PICO_PIN_DC, 0);
    spi_write_blocking(DIL_PICO_SPI, &ramwr, 1);
    gpio_put(DIL_PICO_PIN_DC, 1);
    uint8_t out[128];
    size_t  left = (size_t)w * (size_t)h * 2;
    while (left)
    {
        const size_t n = left < sizeof out ? left : sizeof out;
        for (size_t i = 0; i + 1 < n; i += 2)
        {
            out[i]     = pixels[i + 1];
            out[i + 1] = pixels[i];
        }
        spi_write_blocking(DIL_PICO_SPI, out, n);
        pixels += n;
        left -= n;
    }
    gpio_put(DIL_PICO_PIN_CS, 1);
}

//---- the buttons and the clock -------------------------------------------------

// The buttons, as keys: each change once, after it has held for 20 ms. `kind` 4 is a key
// going down and 5 one coming up (1 to 3 are a touch layer's, which this board has none of).
int rdil_board_poll(int32_t* kind, int32_t* key, float* x, float* y)
{
    static const int pins[3] = { DIL_PICO_PIN_UP, DIL_PICO_PIN_DOWN, DIL_PICO_PIN_OK };
    static const int keys[3] = { RDIL_KEY_UP, RDIL_KEY_DOWN, RDIL_KEY_RETURN };
    static bool      down[3];
    static uint64_t  since[3];
    const uint64_t   t = time_us_64();
    (void)x;
    (void)y;
    for (int i = 0; i < 3; ++i)
    {
        const bool now_down = !gpio_get((uint)pins[i]);
        if (now_down == down[i])
        {
            since[i] = t;
            continue;
        }
        if (t - since[i] < 20000)
            continue;
        down[i]  = now_down;
        since[i] = t;
        *kind    = now_down ? 4 : 5;
        *key     = keys[i];
        return 1;
    }
    return 0;
}

uint64_t rdil_board_now_us(void) { return time_us_64(); }

void rdil_board_wait_ms(uint32_t ms) { sleep_ms(ms); }

//---- what Rust's standard library asks of its platform -------------------------
//
// Memory is the C library's (the app's allocator asks malloc itself; these two are what
// the standard library falls back to before there is one, and are never freed). There is
// no input, no environment and no arguments; what is printed goes to the SDK's stdio (USB
// or UART, as the build says); a panic prints its message and stops.

void* sys_alloc_aligned(size_t bytes, size_t align) { return memalign(align < 8 ? 8 : align, bytes); }
uint32_t* sys_alloc_words(size_t words) { return (uint32_t*)malloc(words * 4); }

void sys_write(uint32_t fd, const uint8_t* buf, size_t n)
{
    (void)fd;
    fwrite(buf, 1, n, stdout);
}
void sys_log(const uint8_t* msg, size_t n) { sys_write(1, msg, n); }
size_t sys_read(uint32_t fd, uint8_t* buf, size_t n)
{
    (void)fd;
    (void)buf;
    (void)n;
    return 0;
}

// Not random: a device that needs it to be has a ring oscillator to ask (pico_rand).
void sys_rand(uint32_t* out, size_t words)
{
    static uint32_t s = 0x9E3779B9u;
    for (size_t i = 0; i < words; ++i)
    {
        s ^= (uint32_t)time_us_64();
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        out[i] = s;
    }
}

_Noreturn void sys_panic(const uint8_t* msg, size_t n)
{
    fwrite(msg, 1, n, stdout);
    fputc('\n', stdout);
    fflush(stdout);
    for (;;)
        sleep_ms(1000);
}
_Noreturn void sys_halt(void)
{
    for (;;)
        sleep_ms(1000);
}

size_t sys_getenv(uint32_t* out, size_t words, const uint8_t* name, size_t name_len)
{
    (void)out;
    (void)words;
    (void)name;
    (void)name_len;
    return (size_t)-1;   // not set
}
size_t sys_argc(void) { return 0; }
size_t sys_argv(uint32_t* out, size_t words, size_t index)
{
    (void)out;
    (void)words;
    (void)index;
    return 0;
}
size_t sys_cycle_count(void) { return (size_t)time_us_64(); }
void sys_output(uint32_t id, uint32_t value)
{
    (void)id;
    (void)value;
}

int main(void)
{
    stdio_init_all();
    rdil_main();
    for (;;)
        sleep_ms(1000);
}
