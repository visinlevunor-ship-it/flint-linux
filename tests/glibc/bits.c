#include "check.h"
/* <stdbit.h>'s functions, declared here because older headers lack them. */
#define T(sfx, type) \
    extern unsigned stdc_leading_zeros_##sfx(type), stdc_leading_ones_##sfx(type), stdc_trailing_zeros_##sfx(type), stdc_trailing_ones_##sfx(type), \
        stdc_first_leading_zero_##sfx(type), stdc_first_leading_one_##sfx(type), stdc_first_trailing_zero_##sfx(type), stdc_first_trailing_one_##sfx(type), \
        stdc_count_zeros_##sfx(type), stdc_count_ones_##sfx(type), stdc_bit_width_##sfx(type); \
    extern _Bool stdc_has_single_bit_##sfx(type); extern type stdc_bit_floor_##sfx(type), stdc_bit_ceil_##sfx(type); \
    static void test_##sfx(unsigned long long v) { type x = (type)v; \
        printf(#sfx " %llx: %u %u %u %u %u %u %u %u %u %u %u %d %llx", (unsigned long long)x, stdc_leading_zeros_##sfx(x), stdc_leading_ones_##sfx(x), stdc_trailing_zeros_##sfx(x), \
            stdc_trailing_ones_##sfx(x), stdc_first_leading_zero_##sfx(x), stdc_first_leading_one_##sfx(x), stdc_first_trailing_zero_##sfx(x), stdc_first_trailing_one_##sfx(x), \
            stdc_count_zeros_##sfx(x), stdc_count_ones_##sfx(x), stdc_bit_width_##sfx(x), stdc_has_single_bit_##sfx(x), (unsigned long long)stdc_bit_floor_##sfx(x)); \
        if (x <= (type)((type)-1 / 2 + 1)) printf(" %llx", (unsigned long long)stdc_bit_ceil_##sfx(x)); puts(""); }
T(uc, unsigned char) T(us, unsigned short) T(ui, unsigned int) T(ul, unsigned long) T(ull, unsigned long long)
int main(void) {
    unsigned long long v[] = {0, 1, 2, 3, 0x7f, 0x80, 0xff, 0x100, 0x7fff, 0x8000, 0xffff, 0x12345, 0x80000000, 0xffffffff, 0x100000000, 0x8000000000000000, 0xffffffffffffffff, 0xf0f0f0f0f0f0f0f0};
    for (unsigned i = 0; i < sizeof v / sizeof *v; i++) { test_uc(v[i]); test_us(v[i]); test_ui(v[i]); test_ul(v[i]); test_ull(v[i]); }
}
