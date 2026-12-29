// Thread-local variable fixture for TLV descriptor testing.
#include <stdio.h>

_Thread_local int tls_counter = 42;
_Thread_local int tls_flag = 0;

// Check the same pair passed to printf. Re-reading the variables here could
// hide a register clobbered by the lookup of the second variable.
__attribute__((noinline)) static int check_values(const char *format, int counter, int flag) {
    printf(format, counter, flag);
    return counter == 43 && flag == 1 ? 0 : 1;
}

int main(void) {
    tls_counter += 1;
    tls_flag = 1;
    return check_values("counter=%d flag=%d\n", tls_counter, tls_flag);
}
