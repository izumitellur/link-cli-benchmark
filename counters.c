#include <libproc.h>
#include <stdint.h>
#include <unistd.h>

int counters(uint64_t *instructions, uint64_t *cycles) {
    struct rusage_info_v4 usage;
    if (proc_pid_rusage(getpid(), RUSAGE_INFO_V4, (rusage_info_t *)&usage) != 0)
        return -1;
    *instructions = usage.ri_instructions;
    *cycles = usage.ri_cycles;
    return 0;
}
