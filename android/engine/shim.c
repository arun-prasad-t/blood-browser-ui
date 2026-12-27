// What the engine needs and Android's C library lacks, or does differently.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <spawn.h>
#include <stdlib.h>
#include <string.h>
#include <sys/syscall.h>
#include <unistd.h>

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
