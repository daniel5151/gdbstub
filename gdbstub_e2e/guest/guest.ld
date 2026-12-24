/* `main` returns to the address in `lr`, which the test target treats as exit. */
ENTRY(main)

/* Linkers disagree on whether the first segment includes the ELF headers. */
PHDRS {
    text PT_LOAD;
    data PT_LOAD;
}

SECTIONS {
    . = 0x8000;
    .text   : { *(.text*) } :text
    .rodata : { *(.rodata*) } :text
    . = 0x10000;
    .data   : { *(.data*) } :data
    .bss    : { *(.bss*) *(COMMON) } :data
    /DISCARD/ : { *(.ARM.exidx*) *(.ARM.attributes) *(.note*) }
}
