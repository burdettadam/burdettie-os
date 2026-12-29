// x86-64 Objective-C dispatch on Darwin and Linux.
// r10 is the byte offset of self (or objc_super*) in the saved arguments.
// A memory return uses rdi for the result buffer, moving self and SEL to
// rsi and rdx. r11 selects ordinary, Super or Super2 lookup.

#ifdef __APPLE__
#define CSYM(name) _##name
#else
#define CSYM(name) name
#endif

#ifdef __x86_64__

.global CSYM(shim_objc_msg_send_x86_64_asm)
.global CSYM(shim_objc_msg_send_fp2ret_x86_64_asm)
.global CSYM(shim_objc_msg_send_stret_x86_64_asm)
.global CSYM(shim_objc_msg_send_super_x86_64_asm)
.global CSYM(shim_objc_msg_send_super_stret_x86_64_asm)
.global CSYM(shim_objc_msg_send_super2_x86_64_asm)
.global CSYM(shim_objc_msg_send_super2_stret_x86_64_asm)
.p2align 4

CSYM(shim_objc_msg_send_x86_64_asm):
CSYM(shim_objc_msg_send_fp2ret_x86_64_asm):
    xorl    %r10d, %r10d
    xorl    %r11d, %r11d
    jmp     .Lsave

CSYM(shim_objc_msg_send_stret_x86_64_asm):
    movl    $8, %r10d
    xorl    %r11d, %r11d
    jmp     .Lsave

CSYM(shim_objc_msg_send_super_x86_64_asm):
    xorl    %r10d, %r10d
    movl    $1, %r11d
    jmp     .Lsave

CSYM(shim_objc_msg_send_super_stret_x86_64_asm):
    movl    $8, %r10d
    movl    $1, %r11d
    jmp     .Lsave

CSYM(shim_objc_msg_send_super2_x86_64_asm):
    xorl    %r10d, %r10d
    movl    $2, %r11d
    jmp     .Lsave

CSYM(shim_objc_msg_send_super2_stret_x86_64_asm):
    movl    $8, %r10d
    movl    $2, %r11d

.Lsave:
    // 6 integer arguments, 8 vector arguments and the variadic vector
    // count in al. The stack is 16-byte aligned at each lookup call.
    subq    $184, %rsp
    movq    %rdi,   (%rsp)
    movq    %rsi,  8(%rsp)
    movq    %rdx, 16(%rsp)
    movq    %rcx, 24(%rsp)
    movq    %r8,  32(%rsp)
    movq    %r9,  40(%rsp)
    movaps  %xmm0,  48(%rsp)
    movaps  %xmm1,  64(%rsp)
    movaps  %xmm2,  80(%rsp)
    movaps  %xmm3,  96(%rsp)
    movaps  %xmm4, 112(%rsp)
    movaps  %xmm5, 128(%rsp)
    movaps  %xmm6, 144(%rsp)
    movaps  %xmm7, 160(%rsp)
    movb    %al, 176(%rsp)

    movq    (%rsp,%r10), %rdi
    movq    8(%rsp,%r10), %rsi
    testq   %rdi, %rdi
    jz      .Lnil
    testl   %r11d, %r11d
    jnz     .Lsuper
    callq   CSYM(objc_msg_lookup_imp)
    jmp     .Lrestore

.Lsuper:
    // Lookup needs (self, class, SEL). Only replace the objc_super*
    // slot with self for the IMP, leaving the result buffer intact.
    movq    %rsi, %rdx
    movq    8(%rdi), %rsi
    movq    (%rdi), %rdi
    movq    %rdi, (%rsp,%r10)
    testq   %rdi, %rdi
    jz      .Lnil
    cmpl    $2, %r11d
    je      .Lsuper2
    callq   CSYM(objc_msg_super_lookup_imp)
    jmp     .Lrestore
.Lsuper2:
    callq   CSYM(objc_msg_super2_lookup_imp)

.Lrestore:
    movq    %rax, %r11
    movq      (%rsp), %rdi
    movq     8(%rsp), %rsi
    movq    16(%rsp), %rdx
    movq    24(%rsp), %rcx
    movq    32(%rsp), %r8
    movq    40(%rsp), %r9
    movaps   48(%rsp), %xmm0
    movaps   64(%rsp), %xmm1
    movaps   80(%rsp), %xmm2
    movaps   96(%rsp), %xmm3
    movaps  112(%rsp), %xmm4
    movaps  128(%rsp), %xmm5
    movaps  144(%rsp), %xmm6
    movaps  160(%rsp), %xmm7
    movb    176(%rsp), %al
    addq    $184, %rsp
    jmpq    *%r11

.Lnil:
    addq    $184, %rsp
    xorq    %rax, %rax
    xorps   %xmm0, %xmm0
    ret

#endif /* __x86_64__ */
