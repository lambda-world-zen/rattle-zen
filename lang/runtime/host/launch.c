// launch PROGRAM FOLDER APP [ARGUMENT]...
// launch --program PROGRAM [--program PROGRAM]... FOLDER APP [ARGUMENT]...
// Starts APP with an empty environment and serves it one thing on descriptor 3: running PROGRAM, in FOLDER, with an
// empty environment, no input, no other open file, a deadline and bounded output. APP cannot name another program.
// Lent several, it says which by its place in that list, 0 the first, in the upper half of the request's first word;
// the lower half counts the arguments. A place past the list starts nothing and is answered NOT_LENT.
// Ends with APP's own exit code. host.rt holds the other side of the conversation.
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <spawn.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

enum { EXITED, SIGNALLED, DEADLINE, TOO_MUCH, CANNOT_START, NOT_LENT };
enum { MOST_ARGUMENTS = 4096, MOST_TEXT = 262144, MOST_MS = 600000, MOST_OUTPUT = 16 << 20, MOST_PROGRAMS = 64 };
static char *no_environment[] = { NULL };
static const char *programs[MOST_PROGRAMS], *folder;
static uint32_t lent;

static void die(const char *what) { perror(what); exit(70); }
static int64_t now_ms(void) { return clock_gettime_nsec_np(CLOCK_MONOTONIC) / 1000000; }
static int take(int fd, void *to, size_t n) {
  for (char *p = to; n;) { ssize_t r = read(fd, p, n); if (r < 0 && errno == EINTR) continue; if (r <= 0) return 0; p += r; n -= r; }
  return 1;
}
static int give(int fd, const void *from, size_t n) {
  for (const char *p = from; n;) { ssize_t r = write(fd, p, n); if (r < 0 && errno == EINTR) continue; if (r <= 0) return 0; p += r; n -= r; }
  return 1;
}

// Default signals, own process group if asked, and no descriptor but those the actions name.
static int start(pid_t *child, const char *path, char **argv, posix_spawn_file_actions_t *actions, short more) {
  posix_spawnattr_t a; sigset_t all, none; sigfillset(&all); sigemptyset(&none);
  posix_spawnattr_init(&a); posix_spawnattr_setsigdefault(&a, &all); posix_spawnattr_setsigmask(&a, &none);
  posix_spawnattr_setpgroup(&a, 0);
  posix_spawnattr_setflags(&a, POSIX_SPAWN_SETSIGDEF | POSIX_SPAWN_SETSIGMASK | POSIX_SPAWN_CLOEXEC_DEFAULT | more);
  int failed = posix_spawn(child, path, actions, &a, argv, no_environment);
  posix_spawnattr_destroy(&a);
  return failed;
}

struct pipe_end { int fd; char *bytes; uint32_t size; };

// Reads what is there. Returns 0 once the two together would pass the limit.
static int drain(struct pipe_end *p, const struct pipe_end *other, uint32_t most) {
  char b[65536];
  while (p->fd >= 0) {
    ssize_t r = read(p->fd, b, sizeof b);
    if (r < 0 && errno == EINTR) continue;
    if (r < 0 && errno == EAGAIN) return 1;
    if (r <= 0) { close(p->fd); p->fd = -1; return 1; }
    if ((uint64_t)p->size + other->size + r > most) return 0;
    p->bytes = realloc(p->bytes, p->size + r); if (!p->bytes) die("realloc");
    memcpy(p->bytes + p->size, b, r); p->size += r;
  }
  return 1;
}

// Returns 0 when APP is gone.
static int run(int app, const char *program, char **argv, uint32_t ms, uint32_t most) {
  int out[2], err[2]; pid_t child;
  if (pipe(out) || pipe(err)) die("pipe");
  posix_spawn_file_actions_t f; posix_spawn_file_actions_init(&f);
  posix_spawn_file_actions_addopen(&f, 0, "/dev/null", O_RDONLY, 0);
  posix_spawn_file_actions_adddup2(&f, out[1], 1);
  posix_spawn_file_actions_adddup2(&f, err[1], 2);
  posix_spawn_file_actions_addchdir_np(&f, folder);
  int64_t end = now_ms() + ms;
  int failed = start(&child, program, argv, &f, POSIX_SPAWN_SETPGROUP);
  posix_spawn_file_actions_destroy(&f); close(out[1]); close(err[1]);
  if (failed) { close(out[0]); close(err[0]); uint32_t h[4] = { CANNOT_START, failed, 0, 0 }; return give(app, h, sizeof h); }
  struct pipe_end o = { out[0], NULL, 0 }, e = { err[0], NULL, 0 };
  fcntl(o.fd, F_SETFL, O_NONBLOCK); fcntl(e.fd, F_SETFL, O_NONBLOCK);
  int how = EXITED, here = 1;
  for (;;) {
    siginfo_t i; memset(&i, 0, sizeof i);
    int over = waitid(P_PID, child, &i, WEXITED | WNOHANG | WNOWAIT) == 0 && i.si_pid == child;
    if (!drain(&o, &e, most) || !drain(&e, &o, most)) { how = TOO_MUCH; break; }
    if (over) break;
    int64_t left = end - now_ms();
    if (left <= 0) { how = DEADLINE; break; }
    // APP says nothing while it waits, so anything on its descriptor means that it is gone.
    struct pollfd p[3] = { { app, POLLIN, 0 }, { o.fd, POLLIN, 0 }, { e.fd, POLLIN, 0 } };
    poll(p, 3, left < 10 ? (int)left : 10);
    if (p[0].revents) { here = 0; break; }
  }
  kill(-child, SIGKILL); // the whole group, while the unreaped child still keeps its number
  int status = 0; while (waitpid(child, &status, 0) < 0 && errno == EINTR) {}
  if (o.fd >= 0) close(o.fd);
  if (e.fd >= 0) close(e.fd);
  uint32_t value = WEXITSTATUS(status);
  if (how == EXITED && WIFSIGNALED(status)) { how = SIGNALLED; value = WTERMSIG(status); }
  if (how != EXITED) o.size = e.size = 0;
  uint32_t h[4] = { how, value, o.size, e.size };
  here = here && give(app, h, sizeof h) && give(app, o.bytes, o.size) && give(app, e.bytes, e.size);
  free(o.bytes); free(e.bytes);
  return here;
}

static void serve(int app) {
  static char text[MOST_TEXT + 1]; static char *argv[MOST_ARGUMENTS + 2]; uint32_t q[4];
  if (!give(app, "ZENHOST1", 8)) return;
  while (take(app, q, sizeof q)) {
    uint32_t place = q[0] >> 16, count = q[0] & 0xffff;
    if (count > MOST_ARGUMENTS || q[1] > MOST_TEXT || !take(app, text, q[1])) return;
    uint32_t n = 0, at = 0;
    argv[n++] = place < lent ? (char *)programs[place] : NULL;
    for (; at < q[1] && n <= count; at += strlen(text + at) + 1) argv[n++] = text + at;
    if (at != q[1] || n != count + 1 || (q[1] && text[q[1] - 1])) return;
    argv[n] = NULL;
    if (place >= lent) { uint32_t h[4] = { NOT_LENT, 0, 0, 0 }; if (!give(app, h, sizeof h)) return; continue; }
    if (!run(app, programs[place], argv, q[2] < MOST_MS ? q[2] : MOST_MS, q[3] < MOST_OUTPUT ? q[3] : MOST_OUTPUT)) return;
  }
}

int main(int argc, char **argv) {
  int next = 1, bad = 0;
  while (next + 1 < argc && !strcmp(argv[next], "--program")) {
    if (lent == MOST_PROGRAMS || argv[next + 1][0] != '/') { bad = 1; break; }
    programs[lent++] = argv[next + 1]; next += 2;
  }
  if (!lent && !bad && next < argc && argv[next][0] == '/') programs[lent++] = argv[next++];
  if (bad || !lent || argc < next + 2 || argv[next][0] != '/') {
    fputs("usage: launch /PROGRAM /FOLDER APP [ARGUMENT]...\n   or: launch --program /PROGRAM [--program /PROGRAM]... /FOLDER APP [ARGUMENT]... (64 programs at most)\n", stderr); return 64;
  }
  folder = argv[next]; char **mine = argv + next + 1;
  signal(SIGPIPE, SIG_IGN);
  for (int fd = 0; fd < 3; fd++) if (fcntl(fd, F_GETFD) < 0 && open("/dev/null", O_RDWR) < 0) die("/dev/null");
  int pair[2]; pid_t app;
  if (socketpair(AF_UNIX, SOCK_STREAM, 0, pair)) die("socketpair");
  int theirs = fcntl(pair[1], F_DUPFD, 10); if (theirs < 0) die("dup"); close(pair[1]);
  posix_spawn_file_actions_t f; posix_spawn_file_actions_init(&f);
  for (int fd = 0; fd < 3; fd++) posix_spawn_file_actions_addinherit_np(&f, fd);
  posix_spawn_file_actions_adddup2(&f, theirs, 3);
  int failed = start(&app, mine[0], mine, &f, 0);
  if (failed) { errno = failed; die(mine[0]); }
  close(theirs);
  serve(pair[0]);
  close(pair[0]);
  int status = 0; while (waitpid(app, &status, 0) < 0 && errno == EINTR) {}
  return WIFSIGNALED(status) ? 128 + WTERMSIG(status) : WEXITSTATUS(status);
}
