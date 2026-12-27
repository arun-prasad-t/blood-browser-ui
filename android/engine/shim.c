// Android's C library has these only from Android 11, and the app runs from Android 9.
#include <sys/syscall.h>
#include <unistd.h>

__attribute__((visibility("hidden"))) int memfd_create(const char *name, unsigned flags) {
    return (int)syscall(__NR_memfd_create, name, flags);
}
