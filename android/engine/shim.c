// What the engine needs and Android's C library lacks, or does differently.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <spawn.h>
#include <stdarg.h>
#include <stdlib.h>
#include <string.h>
#include <sys/syscall.h>
#include <unistd.h>

#define EPOLL_PWAIT2 441

// The engine first tries epoll_pwait2, and uses epoll_wait where the kernel doesn't have it. Android stops an app
// that makes a system call its version doesn't list, and translators on x86 pass this one's events on in the wrong
// layout, so it always gets the answer that it's missing.
__attribute__((visibility("hidden"))) long syscall(long number, ...) {
    if (number == EPOLL_PWAIT2) {
        errno = ENOSYS;
        return -1;
    }
    va_list list;
    va_start(list, number);
    register long x8 __asm__("x8") = number;
    register long x0 __asm__("x0") = va_arg(list, long);
    register long x1 __asm__("x1") = va_arg(list, long);
    register long x2 __asm__("x2") = va_arg(list, long);
    register long x3 __asm__("x3") = va_arg(list, long);
    register long x4 __asm__("x4") = va_arg(list, long);
    register long x5 __asm__("x5") = va_arg(list, long);
    va_end(list);
    __asm__ volatile("svc #0" : "+r"(x0) : "r"(x8), "r"(x1), "r"(x2), "r"(x3), "r"(x4), "r"(x5) : "memory", "cc");
    if ((unsigned long)x0 > -4096UL) {
        errno = (int)-x0;
        return -1;
    }
    return x0;
}

// Part of the library only from Android 11, and the app runs from Android 9.
__attribute__((visibility("hidden"))) int memfd_create(const char *name, unsigned flags) {
    return (int)syscall(__NR_memfd_create, name, flags);
}

// The engine starts itself again for every page, by way of /proc/self/exe. Where Arm programs are translated, as on
// x86 emulators and Chromebooks, that is the translator. The app says where the engine really is.
__attribute__((visibility("hidden"))) int posix_spawnp(pid_t *pid, const char *file, const posix_spawn_file_actions_t *actions,
                                                       const posix_spawnattr_t *attributes, char *const argv[], char *const env[]) {
    const char *program = getenv("BLOOD_PROGRAM");
    if (program && strcmp(file, "/proc/self/exe") == 0) file = program;
    if (strchr(file, '/')) return posix_spawn(pid, file, actions, attributes, argv, env);
    int (*real)(pid_t *, const char *, const posix_spawn_file_actions_t *, const posix_spawnattr_t *, char *const[], char *const[]) =
        dlsym(RTLD_NEXT, "posix_spawnp");
    return real(pid, file, actions, attributes, argv, env);
}
