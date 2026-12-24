/* Vanta runtime for hosted Linux and Windows targets.
 *
 * Panics print a message with the Vanta source location and exit with
 * status 101. Allocation failure is reported as a panic.
 */
#define VT_RT_IMPL 1
#include "vanta_rt.h"

#include <stdio.h>
#include <stdlib.h>

#if defined(_WIN32)
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <io.h>
#else
#include <pthread.h>
#include <unistd.h>
#include <errno.h>
#include <sys/wait.h>
#endif

static int vt_argc;
static char **vt_argv;

/* ---- output ---- */

static void vt_write_all(int fd, const void *data, size_t len) {
    const char *p = (const char *)data;
#if defined(_WIN32)
    HANDLE h = GetStdHandle(fd == 2 ? STD_ERROR_HANDLE : STD_OUTPUT_HANDLE);
    while (len > 0) {
        DWORD chunk = len > 0x40000000u ? 0x40000000u : (DWORD)len;
        DWORD written = 0;
        if (!WriteFile(h, p, chunk, &written, NULL) || written == 0) return;
        p += written;
        len -= written;
    }
#else
    while (len > 0) {
        ssize_t n = write(fd, p, len);
        if (n < 0) {
            if (errno == EINTR) continue;
            return;
        }
        p += n;
        len -= (size_t)n;
    }
#endif
}

intptr_t vt_write(int32_t fd, const uint8_t *data, size_t len) {
    vt_write_all(fd, data, len);
    return (intptr_t)len;
}

/* ---- panics ---- */

static void vt_panic_header(void) {
    static const char msg[] = "panic: ";
    vt_write_all(2, msg, sizeof msg - 1);
}

static VT_NORETURN void vt_panic_finish(const char *file, int line) {
    char buf[64];
    vt_write_all(2, "\n  at ", 6);
    if (file) vt_write_all(2, file, strlen(file));
    int n = snprintf(buf, sizeof buf, ":%d\n", line);
    if (n > 0) vt_write_all(2, buf, (size_t)n);
    exit(101);
}

void vt_panic_cstr(const char *msg, const char *file, int line) {
    vt_panic_header();
    vt_write_all(2, msg, strlen(msg));
    vt_panic_finish(file, line);
}

void vt_panic_str(vt_str msg, const char *file, int line) {
    vt_panic_header();
    vt_write_all(2, msg.ptr, msg.len);
    vt_panic_finish(file, line);
}

void vt_panic_unreachable(const char *file, int line) {
    vt_panic_cstr("entered code the compiler considered unreachable", file, line);
}

void vt_panic_overflow(const char *what, const char *file, int line) {
    char buf[96];
    snprintf(buf, sizeof buf, "integer overflow in %s", what);
    vt_panic_cstr(buf, file, line);
}

void vt_panic_bounds(size_t index, size_t len, const char *file, int line) {
    char buf[128];
    snprintf(buf, sizeof buf, "index %zu is out of bounds for length %zu", index, len);
    vt_panic_cstr(buf, file, line);
}

void vt_assert_fail(const char *cond, vt_str msg, const char *file, int line) {
    vt_panic_header();
    static const char a[] = "assertion failed: ";
    vt_write_all(2, a, sizeof a - 1);
    vt_write_all(2, cond, strlen(cond));
    if (msg.len) {
        vt_write_all(2, " (", 2);
        vt_write_all(2, msg.ptr, msg.len);
        vt_write_all(2, ")", 1);
    }
    vt_panic_finish(file, line);
}

void vt_contract_fail(const char *clause, const char *file, int line) {
    vt_panic_header();
    static const char a[] = "contract violated: ";
    vt_write_all(2, a, sizeof a - 1);
    vt_write_all(2, clause, strlen(clause));
    vt_panic_finish(file, line);
}

/* ---- memory ---- */

void *vt_alloc(size_t size, size_t align) {
    if (size == 0) size = 1;
    void *p;
#if defined(_WIN32)
    p = align > 16 ? _aligned_malloc(size, align) : malloc(size);
#else
    if (align > 16) {
        if (posix_memalign(&p, align, size) != 0) p = NULL;
    } else {
        p = malloc(size);
    }
#endif
    if (!p) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    return p;
}

void *vt_realloc(void *old, size_t old_size, size_t new_size, size_t align) {
    if (align > 16) {
        void *p = vt_alloc(new_size, align);
        memcpy(p, old, old_size < new_size ? old_size : new_size);
        vt_free(old, old_size, align);
        return p;
    }
    void *p = realloc(old, new_size ? new_size : 1);
    if (!p) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    return p;
}

void vt_free(void *p, size_t size, size_t align) {
    (void)size;
    if (!p) return;
#if defined(_WIN32)
    if (align > 16) { _aligned_free(p); return; }
#else
    (void)align;
#endif
    free(p);
}

void vt_copy(void *dst, const void *src, size_t n) {
    if (n) memmove(dst, src, n);
}

/* ---- UTF-8 ---- */

bool vt_utf8_valid(const uint8_t *p, size_t n) {
    size_t i = 0;
    while (i < n) {
        uint8_t c = p[i];
        if (c < 0x80) { i++; continue; }
        size_t len;
        uint32_t cp;
        if ((c & 0xE0) == 0xC0) { len = 2; cp = c & 0x1F; }
        else if ((c & 0xF0) == 0xE0) { len = 3; cp = c & 0x0F; }
        else if ((c & 0xF8) == 0xF0) { len = 4; cp = c & 0x07; }
        else return false;
        if (i + len > n) return false;
        for (size_t k = 1; k < len; k++) {
            if ((p[i + k] & 0xC0) != 0x80) return false;
            cp = (cp << 6) | (p[i + k] & 0x3F);
        }
        if ((len == 2 && cp < 0x80) || (len == 3 && cp < 0x800) || (len == 4 && cp < 0x10000)) return false;
        if (cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) return false;
        i += len;
    }
    return true;
}

/* ---- number formatting ---- */

/* Shortest decimal text that reads back as the same value. */
/* Shortest round-trip formatting: the fewest significant digits that parse
   back to the same value, laid out positionally for exponents -5..16
   (`10.0`, `0.001`) and in scientific notation otherwise (`1.5e301`). */
static size_t vt_format_float(double v, int is_f32, uint8_t *out, size_t cap) {
    char buf[64];
    if (v != v) { memcpy(buf, "nan", 4); }
    else if (v == 1.0 / 0.0) { memcpy(buf, "inf", 4); }
    else if (v == -1.0 / 0.0) { memcpy(buf, "-inf", 5); }
    else if (v == 0.0) { memcpy(buf, signbit(v) ? "-0.0" : "0.0", signbit(v) ? 5 : 4); }
    else {
        char sci[40];
        int maxp = is_f32 ? 9 : 17;
        for (int prec = 0; prec < maxp; prec++) {
            snprintf(sci, sizeof sci, "%.*e", prec, v);
            if (is_f32 ? (strtof(sci, NULL) == (float)v) : (strtod(sci, NULL) == v)) break;
        }
        /* sci is [-]d[.ddd]e[+-]xx: collect the digits and the exponent. */
        char digits[24];
        int nd = 0, neg = 0;
        const char *c = sci;
        if (*c == '-') { neg = 1; c++; }
        for (; *c && *c != 'e'; c++) if (*c >= '0' && *c <= '9') digits[nd++] = *c;
        int exp = atoi(c + 1);
        while (nd > 1 && digits[nd - 1] == '0') nd--;
        char *o = buf;
        if (neg) *o++ = '-';
        if (exp >= -5 && exp < 17) {
            if (exp < 0) {
                *o++ = '0'; *o++ = '.';
                for (int i = 0; i < -exp - 1; i++) *o++ = '0';
                for (int i = 0; i < nd; i++) *o++ = digits[i];
            } else {
                for (int i = 0; i <= exp; i++) *o++ = i < nd ? digits[i] : '0';
                *o++ = '.';
                if (nd > exp + 1) { for (int i = exp + 1; i < nd; i++) *o++ = digits[i]; }
                else *o++ = '0';
            }
        } else {
            *o++ = digits[0];
            if (nd > 1) { *o++ = '.'; for (int i = 1; i < nd; i++) *o++ = digits[i]; }
            o += sprintf(o, "e%d", exp);
        }
        *o = 0;
    }
    size_t n = strlen(buf);
    if (n > cap) n = cap;
    memcpy(out, buf, n);
    return n;
}

size_t vt_format_f64(double v, uint8_t *out, size_t cap) { return vt_format_float(v, 0, out, cap); }

size_t vt_format_f32(float v, uint8_t *out, size_t cap) { return vt_format_float((double)v, 1, out, cap); }

/* Parses a decimal float; returns false if the whole text is not a number. */
bool vt_parse_f64(const uint8_t *p, size_t n, double *out) {
    char buf[128];
    if (n == 0 || n >= sizeof buf) return false;
    memcpy(buf, p, n);
    buf[n] = 0;
    char *end;
    double v = strtod(buf, &end);
    if (end != buf + n) return false;
    *out = v;
    return true;
}

/* ---- threads ---- */

typedef struct {
#if defined(_WIN32)
    HANDLE handle;
#else
    pthread_t handle;
#endif
} vt_thread;

typedef struct {
    void (*fn)(void *);
    void *arg;
} vt_thread_start;

#if defined(_WIN32)
static DWORD WINAPI vt_thread_main(LPVOID p) {
    vt_thread_start s = *(vt_thread_start *)p;
    free(p);
    s.fn(s.arg);
    return 0;
}
#else
static void *vt_thread_main(void *p) {
    vt_thread_start s = *(vt_thread_start *)p;
    free(p);
    s.fn(s.arg);
    return NULL;
}
#endif

static bool vt_thread_create(vt_thread *t, void (*fn)(void *), void *arg) {
    vt_thread_start *s = (vt_thread_start *)malloc(sizeof *s);
    if (!s) return false;
    s->fn = fn;
    s->arg = arg;
#if defined(_WIN32)
    t->handle = CreateThread(NULL, 0, vt_thread_main, s, 0, NULL);
    if (!t->handle) { free(s); return false; }
#else
    if (pthread_create(&t->handle, NULL, vt_thread_main, s) != 0) { free(s); return false; }
#endif
    return true;
}

static void vt_thread_join(vt_thread *t) {
#if defined(_WIN32)
    WaitForSingleObject(t->handle, INFINITE);
    CloseHandle(t->handle);
#else
    pthread_join(t->handle, NULL);
#endif
}

static size_t vt_cpu_count(void) {
#if defined(_WIN32)
    SYSTEM_INFO si;
    GetSystemInfo(&si);
    return si.dwNumberOfProcessors ? si.dwNumberOfProcessors : 1;
#else
    long n = sysconf(_SC_NPROCESSORS_ONLN);
    return n > 0 ? (size_t)n : 1;
#endif
}

/* ---- tasks: each spawned task runs on its own OS thread ---- */

struct vt_task {
    vt_thread thread;
    void (*fn)(void *);
    size_t result_offset;
    bool joined;
    bool inline_run;
    _Alignas(16) unsigned char args[];
};

static void vt_task_entry(void *p) {
    vt_task *t = (vt_task *)p;
    t->fn(t->args);
}

vt_task *vt_task_spawn(void (*fn)(void *), const void *args, size_t size, size_t result_offset) {
    vt_task *t = (vt_task *)malloc(sizeof(vt_task) + size);
    if (!t) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    t->fn = fn;
    t->result_offset = result_offset;
    t->joined = false;
    t->inline_run = false;
    memcpy(t->args, args, size);
    if (!vt_thread_create(&t->thread, vt_task_entry, t)) {
        /* No thread available: run the task now so the program still makes progress. */
        t->inline_run = true;
        fn(t->args);
    }
    return t;
}

void vt_task_join(vt_task *t) {
    if (!t || t->joined) return;
    if (!t->inline_run) vt_thread_join(&t->thread);
    t->joined = true;
}

void *vt_task_result(vt_task *t) { return t->args + t->result_offset; }

void vt_task_free(vt_task *t) { free(t); }

/* ---- parallel loops ---- */

typedef struct {
    void (*fn)(void *, size_t, size_t, size_t);
    void *ctx;
    size_t lo, hi, worker;
} vt_chunk;

static void vt_chunk_run(void *p) {
    vt_chunk *c = (vt_chunk *)p;
    c->fn(c->ctx, c->lo, c->hi, c->worker);
}

/* Small loops run on the calling thread: starting threads costs more than they save. */
#define VT_PARALLEL_MIN_ITERS 4096

size_t vt_parallel_workers(size_t count) {
    if (count < VT_PARALLEL_MIN_ITERS) return 1;
    size_t n = vt_cpu_count();
    const char *env = getenv("VANTA_THREADS");
    if (env && atoi(env) > 0) n = (size_t)atoi(env);
    if (n > VT_MAX_WORKERS) n = VT_MAX_WORKERS;
    if (n > count) n = count;
    return n ? n : 1;
}

void vt_parallel_for(size_t count, size_t workers, void (*fn)(void *, size_t, size_t, size_t), void *ctx) {
    if (workers <= 1 || count == 0) {
        fn(ctx, 0, count, 0);
        return;
    }
    vt_chunk chunks[VT_MAX_WORKERS];
    vt_thread threads[VT_MAX_WORKERS];
    bool started[VT_MAX_WORKERS];
    size_t per = count / workers, extra = count % workers, lo = 0;
    for (size_t w = 0; w < workers; w++) {
        size_t n = per + (w < extra ? 1 : 0);
        chunks[w] = (vt_chunk){fn, ctx, lo, lo + n, w};
        lo += n;
    }
    /* Chunk 0 runs on this thread. */
    for (size_t w = 1; w < workers; w++) started[w] = vt_thread_create(&threads[w], vt_chunk_run, &chunks[w]);
    vt_chunk_run(&chunks[0]);
    for (size_t w = 1; w < workers; w++) {
        if (started[w]) vt_thread_join(&threads[w]);
        else vt_chunk_run(&chunks[w]);
    }
}

/* ---- process ---- */

void vt_rt_init(int argc, char **argv) {
    vt_argc = argc;
    vt_argv = argv;
#if defined(_WIN32)
    SetConsoleOutputCP(CP_UTF8);
#endif
}

size_t vt_arg_count(void) { return (size_t)vt_argc; }

vt_str vt_arg(size_t i) {
    if (i >= (size_t)vt_argc) return (vt_str){0, 0};
    return (vt_str){(const uint8_t *)vt_argv[i], strlen(vt_argv[i])};
}

void vt_exit(int32_t code) {
    fflush(stdout);
    exit(code);
}

/* ---- tests ----
 * The test binary runs one test per process so a panic fails only that test:
 *   binary --list         prints the test names
 *   binary --run N        runs test N
 *   binary                runs every test in its own child process
 */
static int vt_run_child(const char *self, size_t index) {
#if defined(_WIN32)
    char cmd[1024];
    snprintf(cmd, sizeof cmd, "\"%s\" --run %zu", self, index);
    STARTUPINFOA si;
    PROCESS_INFORMATION pi;
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    if (!CreateProcessA(NULL, cmd, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi)) return 1;
    WaitForSingleObject(pi.hProcess, INFINITE);
    DWORD code = 1;
    GetExitCodeProcess(pi.hProcess, &code);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
    return (int)code;
#else
    fflush(stdout);
    pid_t pid = fork();
    if (pid < 0) return 1;
    if (pid == 0) {
        char num[32];
        snprintf(num, sizeof num, "%zu", index);
        execl(self, self, "--run", num, (char *)NULL);
        _exit(127);
    }
    int status = 0;
    while (waitpid(pid, &status, 0) < 0 && errno == EINTR) {}
    if (WIFEXITED(status)) return WEXITSTATUS(status);
    return 128 + (WIFSIGNALED(status) ? WTERMSIG(status) : 0);
#endif
}

int vt_test_main(const vt_test_case *tests, size_t count, int argc, char **argv) {
    if (argc >= 2 && strcmp(argv[1], "--list") == 0) {
        for (size_t i = 0; i < count; i++) printf("%s\n", tests[i].name);
        return 0;
    }
    if (argc >= 3 && strcmp(argv[1], "--run") == 0) {
        size_t i = (size_t)strtoull(argv[2], NULL, 10);
        if (i >= count) return 2;
        tests[i].run();
        return 0;
    }
    size_t failed = 0;
    for (size_t i = 0; i < count; i++) {
        int code = vt_run_child(argv[0], i);
        printf("%s %s\n", code == 0 ? "PASS" : "FAIL", tests[i].name);
        if (code != 0) failed++;
    }
    return failed ? 1 : 0;
}
