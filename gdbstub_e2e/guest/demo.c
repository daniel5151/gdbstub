// Something for the debugger to load, step through, and set breakpoints in.
//
// Tests should refer to symbols (and the `LINE:` markers) rather than addresses
// or line numbers, since those move around between compiler versions.

volatile int counter;
volatile int source = 7;
// set this to keep the guest running
volatile int spin;
// scratch space for tests
unsigned char buffer[0x4000];

int bump(int by) {
    counter += by;
    return counter;
}

int main(void) {
    int total = 0; // LINE: start

    while (spin) // LINE: spin
        ;

    for (int i = 1; i <= 3; i++)
        total += bump(i); // LINE: loop

    total += source;        // LINE: read-source
    __asm__("swi #4");      // LINE: syscall
    __asm__("swi #5");
    return total; // 1 + 3 + 6 + 7 = 17
}
