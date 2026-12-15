/* kproof: stand-in for kwant.app in the S3a --direct TCC proof (throwaway, never merged).
 * Launched by LaunchServices (`open`), so this app is the "responsible process" for every
 * child it spawns. It runs /tmp/kproof/run.sh with /bin/bash, waits, and records the exit code. */
#include <spawn.h>
#include <stdio.h>
#include <sys/wait.h>
#include <unistd.h>
extern char **environ;
int main(void) {
  pid_t pid;
  char *argv[] = {"/bin/bash", "/tmp/kproof/run.sh", NULL};
  int rc = posix_spawn(&pid, "/bin/bash", NULL, NULL, argv, environ);
  int status = 0;
  if (rc == 0) waitpid(pid, &status, 0);
  FILE *f = fopen("/tmp/kproof/exit", "w");
  if (f) { fprintf(f, "spawn=%d status=%d host_pid=%d\n", rc, WEXITSTATUS(status), (int)getpid()); fclose(f); }
  return rc;
}
