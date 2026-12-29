#ifndef ODIN_RECOVERY_H
#define ODIN_RECOVERY_H
// Main thread only. The caller owns each reply and must free it exactly once.
char *odin_shell_call(const char *json);
char *odin_recovery_call(const char *json);
void odin_recovery_free(char *reply);
#endif
