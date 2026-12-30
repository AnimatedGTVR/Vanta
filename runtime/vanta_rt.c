/* Vanta runtime for hosted Linux and Windows targets, and for the browser
 * playground (VT_WEB: WebAssembly with WASI, built with xcc/wcc).
 *
 * Panics print a message with the Vanta source location and exit with
 * status 101. Allocation failure is reported as a panic.
 *
 * In the browser there are no threads, processes or network: tasks and
 * parallel loops run on the one thread, and the rest report an error.
 */
#if defined(__wasm) && !defined(VT_WEB)
#define VT_WEB 1
#endif
#define VT_RT_IMPL 1
#include "vanta_rt.h"

#include <stdio.h>
#include <stdlib.h>

#if defined(_WIN32)
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <io.h>
#elif defined(VT_WEB)
#include <unistd.h>
#include <errno.h>
/* wcc's C library has no strtof; rounding the double gives the same float here. */
#define strtof(s, end) ((float)strtod((s), (end)))
#else
#include <pthread.h>
#include <unistd.h>
#include <errno.h>
#include <sys/wait.h>
#endif

#if defined(VT_WEB)
/* WebAssembly allows unaligned access, and wcc has no _Alignas. */
#define VT_ALIGNAS16
#else
#define VT_ALIGNAS16 _Alignas(16)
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
#elif defined(VT_WEB)
    (void)align; /* Vanta types need at most 16-byte alignment there. */
    p = malloc(size);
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

#if !defined(VT_WEB)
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
#endif

#if defined(VT_WEB)
/* In the browser, JavaScript formats and parses floats exactly; wcc's C library
 * rounds. The playground page provides these imports. Same output format as
 * vt_format_float. */
__attribute__((import_module("vanta"), import_name("format_float")))
extern size_t vt_js_format_float(double v, int32_t is_f32, uint8_t *out, size_t cap);
__attribute__((import_module("vanta"), import_name("parse_float")))
extern int32_t vt_js_parse_float(const uint8_t *p, size_t n, double *out);

size_t vt_format_f64(double v, uint8_t *out, size_t cap) { return vt_js_format_float(v, 0, out, cap); }

size_t vt_format_f32(float v, uint8_t *out, size_t cap) { return vt_js_format_float((double)v, 1, out, cap); }

bool vt_parse_f64(const uint8_t *p, size_t n, double *out) { return vt_js_parse_float(p, n, out) != 0; }
#else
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
#endif

/* ---- threads ---- */

#if defined(VT_WEB)
/* No threads in the browser: creating one fails, so callers run the work inline. */
typedef struct { int unused; } vt_thread;
static bool vt_thread_create(vt_thread *t, void (*fn)(void *), void *arg) { (void)t; (void)fn; (void)arg; return false; }
static void vt_thread_join(vt_thread *t) { (void)t; }
static size_t vt_cpu_count(void) { return 1; }
#else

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

#endif /* VT_WEB */

/* ---- tasks: each spawned task runs on its own OS thread ---- */

struct vt_task {
    vt_thread thread;
    void (*fn)(void *);
    size_t result_offset;
    bool joined;
    bool inline_run;
    VT_ALIGNAS16 unsigned char args[];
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

int vt_main_failed(void) {
    fflush(stdout);
    fputs("error: `main` returned an error\n", stderr);
    return 1;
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

/* Frees memory that a runtime helper returned through an out-parameter. */
void vt_rt_free_buffer(void *p) { free(p); }

/* ---- std.io ---- */

/* Reads one line from standard input without its line ending. Returns the
 * length and stores a malloc'd buffer in *out (free with vt_rt_free_buffer),
 * or returns -1 at end of input. */
int64_t vt_io_read_line(uint8_t **out) {
    size_t cap = 128, n = 0;
    uint8_t *buf = (uint8_t *)malloc(cap);
    if (!buf) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    int c;
    bool any = false;
    while ((c = getchar()) != EOF) {
        any = true;
        if (c == '\n') break;
        if (n + 1 >= cap) {
            cap *= 2;
            uint8_t *nb = (uint8_t *)realloc(buf, cap);
            if (!nb) { free(buf); vt_panic_cstr("out of memory", __FILE__, __LINE__); }
            buf = nb;
        }
        buf[n++] = (uint8_t)c;
    }
    if (!any) { free(buf); *out = NULL; return -1; }
    if (n > 0 && buf[n - 1] == '\r') n--;
    *out = buf;
    return (int64_t)n;
}

/* Reads the rest of standard input. Returns the length and stores a
 * malloc'd buffer in *out (free with vt_rt_free_buffer). */
int64_t vt_io_read_all(uint8_t **out) {
    size_t cap = 4096, n = 0;
    uint8_t *buf = (uint8_t *)malloc(cap);
    if (!buf) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    size_t got;
    while ((got = fread(buf + n, 1, cap - n, stdin)) > 0) {
        n += got;
        if (n == cap) {
            cap *= 2;
            uint8_t *nb = (uint8_t *)realloc(buf, cap);
            if (!nb) { free(buf); vt_panic_cstr("out of memory", __FILE__, __LINE__); }
            buf = nb;
        }
    }
    *out = buf;
    return (int64_t)n;
}

#if !defined(VT_WEB)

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

/* ======================================================================
 * Standard library support (std.io, std.fs, std.env, std.process,
 * std.time, std.system, std.sync, std.thread, std.net).
 *
 * Every function below is reached from Vanta through an `extern`
 * declaration in a stdlib .va file, so none of them is declared in vanta_rt.h.
 *
 * Status codes shared by std.fs, std.env and std.process:
 *   0 success, 1 not found, 2 permission denied, 3 already exists,
 *   4 invalid input, 1000 + n another OS error n (errno or GetLastError).
 * ====================================================================== */

#if defined(_WIN32)
#include <winsock2.h>
#include <ws2tcpip.h>
#else
#include <fcntl.h>
#include <sys/stat.h>
#include <time.h>
#include <sched.h>
#include <spawn.h>
#include <sys/socket.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <netdb.h>
#include <arpa/inet.h>
#include <dirent.h>
#include <poll.h>
#include <signal.h>
extern char **environ;
#endif

enum {
    VT_OK = 0,
    VT_E_NOT_FOUND = 1,
    VT_E_PERMISSION = 2,
    VT_E_EXISTS = 3,
    VT_E_INVALID = 4,
    VT_E_OTHER = 1000
};

#if defined(_WIN32)
static int32_t vt_os_status(DWORD e) {
    switch (e) {
    case ERROR_FILE_NOT_FOUND:
    case ERROR_PATH_NOT_FOUND:
    case ERROR_INVALID_DRIVE:
        return VT_E_NOT_FOUND;
    case ERROR_ACCESS_DENIED:
    case ERROR_SHARING_VIOLATION:
        return VT_E_PERMISSION;
    case ERROR_FILE_EXISTS:
    case ERROR_ALREADY_EXISTS:
        return VT_E_EXISTS;
    case ERROR_INVALID_NAME:
    case ERROR_INVALID_PARAMETER:
    case ERROR_DIRECTORY:
        return VT_E_INVALID;
    default:
        return VT_E_OTHER + (int32_t)e;
    }
}
#define VT_LAST_STATUS() vt_os_status(GetLastError())

/* UTF-8 (not NUL-terminated) to a new NUL-terminated UTF-16 string; NULL if
 * the text is not valid UTF-8 or contains a NUL. Free with free(). */
static wchar_t *vt_wide(const uint8_t *p, size_t n) {
    if (memchr(p, 0, n) || n > 0x7fffffff) return NULL;
    int len = n ? MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)p, (int)n, NULL, 0) : 0;
    if (n && len <= 0) return NULL;
    wchar_t *w = (wchar_t *)malloc(((size_t)len + 1) * sizeof(wchar_t));
    if (!w) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    if (len) MultiByteToWideChar(CP_UTF8, 0, (const char *)p, (int)n, w, len);
    w[len] = 0;
    return w;
}

/* UTF-16 to newly malloc'd UTF-8; returns the length in *len. */
static uint8_t *vt_narrow(const wchar_t *w, size_t wlen, size_t *len) {
    int n = wlen ? WideCharToMultiByte(CP_UTF8, 0, w, (int)wlen, NULL, 0, NULL, NULL) : 0;
    uint8_t *out = (uint8_t *)malloc((size_t)n + 1);
    if (!out) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    if (n) WideCharToMultiByte(CP_UTF8, 0, w, (int)wlen, (char *)out, n, NULL, NULL);
    *len = (size_t)n;
    return out;
}
#else
static int32_t vt_os_status(int e) {
    switch (e) {
    case ENOENT:
    case ENOTDIR:
        return VT_E_NOT_FOUND;
    case EACCES:
    case EPERM:
    case EROFS:
        return VT_E_PERMISSION;
    case EEXIST:
        return VT_E_EXISTS;
    case EINVAL:
    case ENAMETOOLONG:
    case EISDIR:
        return VT_E_INVALID;
    default:
        return VT_E_OTHER + e;
    }
}
#define VT_LAST_STATUS() vt_os_status(errno)

/* A NUL-terminated copy of a path; NULL if it contains a NUL byte. */
static char *vt_cpath(const uint8_t *p, size_t n) {
    if (memchr(p, 0, n)) return NULL;
    char *s = (char *)malloc(n + 1);
    if (!s) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    memcpy(s, p, n);
    s[n] = 0;
    return s;
}
#endif


/* ---- std.fs ---- */

/* Modes: 0 read, 1 write (create or truncate), 2 append (create),
 * 3 create a new file (fails if it exists), 4 read and write (must exist). */
int32_t vt_fs_open(const uint8_t *path, size_t n, int32_t mode, intptr_t *out) {
#if defined(_WIN32)
    wchar_t *w = vt_wide(path, n);
    if (!w) return VT_E_INVALID;
    DWORD access, disp;
    switch (mode) {
    case 0: access = GENERIC_READ; disp = OPEN_EXISTING; break;
    case 1: access = GENERIC_WRITE; disp = CREATE_ALWAYS; break;
    case 2: access = FILE_APPEND_DATA; disp = OPEN_ALWAYS; break;
    case 3: access = GENERIC_WRITE; disp = CREATE_NEW; break;
    case 4: access = GENERIC_READ | GENERIC_WRITE; disp = OPEN_EXISTING; break;
    default: free(w); return VT_E_INVALID;
    }
    HANDLE h = CreateFileW(w, access, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, disp, FILE_ATTRIBUTE_NORMAL, NULL);
    DWORD err = GetLastError();
    free(w);
    if (h == INVALID_HANDLE_VALUE) return vt_os_status(err);
    *out = (intptr_t)h;
    return VT_OK;
#else
    char *p = vt_cpath(path, n);
    if (!p) return VT_E_INVALID;
    int flags;
    switch (mode) {
    case 0: flags = O_RDONLY; break;
    case 1: flags = O_WRONLY | O_CREAT | O_TRUNC; break;
    case 2: flags = O_WRONLY | O_CREAT | O_APPEND; break;
    case 3: flags = O_WRONLY | O_CREAT | O_EXCL; break;
    case 4: flags = O_RDWR; break;
    default: free(p); return VT_E_INVALID;
    }
    int fd;
    do { fd = open(p, flags | O_CLOEXEC, 0666); } while (fd < 0 && errno == EINTR);
    int err = errno;
    free(p);
    if (fd < 0) return vt_os_status(err);
    *out = (intptr_t)fd;
    return VT_OK;
#endif
}

int32_t vt_fs_read(intptr_t h, uint8_t *buf, size_t cap, size_t *got) {
#if defined(_WIN32)
    DWORD chunk = cap > 0x40000000u ? 0x40000000u : (DWORD)cap, n = 0;
    if (!ReadFile((HANDLE)h, buf, chunk, &n, NULL)) {
        DWORD e = GetLastError();
        if (e == ERROR_BROKEN_PIPE || e == ERROR_HANDLE_EOF) { *got = 0; return VT_OK; }
        return vt_os_status(e);
    }
    *got = n;
    return VT_OK;
#else
    ssize_t n;
    do { n = read((int)h, buf, cap); } while (n < 0 && errno == EINTR);
    if (n < 0) return VT_LAST_STATUS();
    *got = (size_t)n;
    return VT_OK;
#endif
}

int32_t vt_fs_write(intptr_t h, const uint8_t *buf, size_t len, size_t *wrote) {
#if defined(_WIN32)
    DWORD chunk = len > 0x40000000u ? 0x40000000u : (DWORD)len, n = 0;
    if (!WriteFile((HANDLE)h, buf, chunk, &n, NULL)) return VT_LAST_STATUS();
    *wrote = n;
    return VT_OK;
#else
    ssize_t n;
    do { n = write((int)h, buf, len); } while (n < 0 && errno == EINTR);
    if (n < 0) return VT_LAST_STATUS();
    *wrote = (size_t)n;
    return VT_OK;
#endif
}

int32_t vt_fs_close(intptr_t h) {
#if defined(_WIN32)
    return CloseHandle((HANDLE)h) ? VT_OK : VT_LAST_STATUS();
#else
    /* The descriptor is released even when close reports an error. */
    return close((int)h) == 0 || errno == EINTR ? VT_OK : VT_LAST_STATUS();
#endif
}

/* Flushes written data to the storage device. */
int32_t vt_fs_sync(intptr_t h) {
#if defined(_WIN32)
    return FlushFileBuffers((HANDLE)h) ? VT_OK : VT_LAST_STATUS();
#else
    return fsync((int)h) == 0 ? VT_OK : VT_LAST_STATUS();
#endif
}

/* Size in bytes of an open file. */
int32_t vt_fs_size(intptr_t h, uint64_t *out) {
#if defined(_WIN32)
    LARGE_INTEGER s;
    if (!GetFileSizeEx((HANDLE)h, &s)) return VT_LAST_STATUS();
    *out = (uint64_t)s.QuadPart;
    return VT_OK;
#else
    struct stat st;
    if (fstat((int)h, &st) != 0) return VT_LAST_STATUS();
    *out = (uint64_t)st.st_size;
    return VT_OK;
#endif
}

/* 0 missing (or inaccessible), 1 file, 2 directory, 3 something else. */
int32_t vt_fs_kind(const uint8_t *path, size_t n) {
#if defined(_WIN32)
    wchar_t *w = vt_wide(path, n);
    if (!w) return 0;
    DWORD a = GetFileAttributesW(w);
    free(w);
    if (a == INVALID_FILE_ATTRIBUTES) return 0;
    return (a & FILE_ATTRIBUTE_DIRECTORY) ? 2 : 1;
#else
    char *p = vt_cpath(path, n);
    if (!p) return 0;
    struct stat st;
    int r = stat(p, &st);
    free(p);
    if (r != 0) return 0;
    if (S_ISREG(st.st_mode)) return 1;
    if (S_ISDIR(st.st_mode)) return 2;
    return 3;
#endif
}

int32_t vt_fs_remove_file(const uint8_t *path, size_t n) {
#if defined(_WIN32)
    wchar_t *w = vt_wide(path, n);
    if (!w) return VT_E_INVALID;
    BOOL ok = DeleteFileW(w);
    DWORD e = GetLastError();
    free(w);
    return ok ? VT_OK : vt_os_status(e);
#else
    char *p = vt_cpath(path, n);
    if (!p) return VT_E_INVALID;
    int r = unlink(p);
    int e = errno;
    free(p);
    return r == 0 ? VT_OK : vt_os_status(e);
#endif
}

int32_t vt_fs_remove_dir(const uint8_t *path, size_t n) {
#if defined(_WIN32)
    wchar_t *w = vt_wide(path, n);
    if (!w) return VT_E_INVALID;
    BOOL ok = RemoveDirectoryW(w);
    DWORD e = GetLastError();
    free(w);
    return ok ? VT_OK : vt_os_status(e);
#else
    char *p = vt_cpath(path, n);
    if (!p) return VT_E_INVALID;
    int r = rmdir(p);
    int e = errno;
    free(p);
    return r == 0 ? VT_OK : vt_os_status(e);
#endif
}

int32_t vt_fs_create_dir(const uint8_t *path, size_t n) {
#if defined(_WIN32)
    wchar_t *w = vt_wide(path, n);
    if (!w) return VT_E_INVALID;
    BOOL ok = CreateDirectoryW(w, NULL);
    DWORD e = GetLastError();
    free(w);
    return ok ? VT_OK : vt_os_status(e);
#else
    char *p = vt_cpath(path, n);
    if (!p) return VT_E_INVALID;
    int r = mkdir(p, 0777);
    int e = errno;
    free(p);
    return r == 0 ? VT_OK : vt_os_status(e);
#endif
}

/* Renames `from` to `to`, replacing an existing file at `to`. */
int32_t vt_fs_rename(const uint8_t *from, size_t fn, const uint8_t *to, size_t tn) {
#if defined(_WIN32)
    wchar_t *a = vt_wide(from, fn), *b = vt_wide(to, tn);
    if (!a || !b) { free(a); free(b); return VT_E_INVALID; }
    BOOL ok = MoveFileExW(a, b, MOVEFILE_REPLACE_EXISTING);
    DWORD e = GetLastError();
    free(a);
    free(b);
    return ok ? VT_OK : vt_os_status(e);
#else
    char *a = vt_cpath(from, fn), *b = vt_cpath(to, tn);
    if (!a || !b) { free(a); free(b); return VT_E_INVALID; }
    int r = rename(a, b);
    int e = errno;
    free(a);
    free(b);
    return r == 0 ? VT_OK : vt_os_status(e);
#endif
}

/* Appends n bytes and a NUL to a growing malloc'd buffer. */
static void vt_buf_push(uint8_t **buf, size_t *cap, size_t *len, const void *data, size_t n, bool nul) {
    size_t need = *len + n + (nul ? 1 : 0);
    if (need > *cap) {
        size_t c = *cap ? *cap : 256;
        while (c < need) c *= 2;
        uint8_t *nb = (uint8_t *)realloc(*buf, c);
        if (!nb) vt_panic_cstr("out of memory", __FILE__, __LINE__);
        *buf = nb;
        *cap = c;
    }
    if (n) memcpy(*buf + *len, data, n);
    *len += n;
    if (nul) (*buf)[(*len)++] = 0;
}

/* The names in a directory, without "." and "..", each followed by a NUL
 * byte, in a malloc'd buffer (free with vt_rt_free_buffer). */
int32_t vt_fs_list_dir(const uint8_t *path, size_t n, uint8_t **out, size_t *len) {
    uint8_t *buf = NULL;
    size_t cap = 0, used = 0;
#if defined(_WIN32)
    wchar_t *w = vt_wide(path, n);
    if (!w) return VT_E_INVALID;
    size_t wl = wcslen(w);
    wchar_t *pattern = (wchar_t *)malloc((wl + 3) * sizeof(wchar_t));
    if (!pattern) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    memcpy(pattern, w, wl * sizeof(wchar_t));
    free(w);
    if (wl > 0 && pattern[wl - 1] != L'\\' && pattern[wl - 1] != L'/') pattern[wl++] = L'\\';
    pattern[wl++] = L'*';
    pattern[wl] = 0;
    WIN32_FIND_DATAW fd;
    HANDLE h = FindFirstFileW(pattern, &fd);
    free(pattern);
    if (h == INVALID_HANDLE_VALUE) return VT_LAST_STATUS();
    do {
        if (wcscmp(fd.cFileName, L".") == 0 || wcscmp(fd.cFileName, L"..") == 0) continue;
        size_t nl = 0;
        uint8_t *name = vt_narrow(fd.cFileName, wcslen(fd.cFileName), &nl);
        vt_buf_push(&buf, &cap, &used, name, nl, true);
        free(name);
    } while (FindNextFileW(h, &fd));
    FindClose(h);
#else
    char *p = vt_cpath(path, n);
    if (!p) return VT_E_INVALID;
    DIR *d = opendir(p);
    free(p);
    if (!d) return VT_LAST_STATUS();
    struct dirent *e;
    while ((e = readdir(d)) != NULL) {
        if (strcmp(e->d_name, ".") == 0 || strcmp(e->d_name, "..") == 0) continue;
        vt_buf_push(&buf, &cap, &used, e->d_name, strlen(e->d_name), true);
    }
    closedir(d);
#endif
    *out = buf;
    *len = used;
    return VT_OK;
}

/* Information about a path. kind: 1 file, 2 directory, 3 something else,
 * 4 a symbolic link (only when follow is 0). mtime: nanoseconds since 1970. */
int32_t vt_fs_stat(const uint8_t *path, size_t n, int32_t follow, int32_t *kind, uint64_t *size, int64_t *mtime, int32_t *readonly) {
#if defined(_WIN32)
    wchar_t *w = vt_wide(path, n);
    if (!w) return VT_E_INVALID;
    WIN32_FILE_ATTRIBUTE_DATA d;
    BOOL ok = GetFileAttributesExW(w, GetFileExInfoStandard, &d);
    DWORD err = GetLastError();
    bool link = ok && (d.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT);
    if (link && follow) {
        /* Ask about the target instead. */
        HANDLE h = CreateFileW(w, FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
        BY_HANDLE_FILE_INFORMATION bi;
        ok = h != INVALID_HANDLE_VALUE && GetFileInformationByHandle(h, &bi);
        err = GetLastError();
        if (h != INVALID_HANDLE_VALUE) CloseHandle(h);
        if (ok) {
            d.dwFileAttributes = bi.dwFileAttributes;
            d.ftLastWriteTime = bi.ftLastWriteTime;
            d.nFileSizeHigh = bi.nFileSizeHigh;
            d.nFileSizeLow = bi.nFileSizeLow;
        }
        link = false;
    }
    free(w);
    if (!ok) return vt_os_status(err);
    *kind = link ? 4 : (d.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) ? 2 : 1;
    *size = *kind == 1 ? (((uint64_t)d.nFileSizeHigh << 32) | d.nFileSizeLow) : 0;
    uint64_t t = ((uint64_t)d.ftLastWriteTime.dwHighDateTime << 32) | d.ftLastWriteTime.dwLowDateTime;
    *mtime = ((int64_t)t - 116444736000000000LL) * 100; /* 100 ns units since 1601 */
    *readonly = (d.dwFileAttributes & FILE_ATTRIBUTE_READONLY) != 0;
    return VT_OK;
#else
    char *p = vt_cpath(path, n);
    if (!p) return VT_E_INVALID;
    struct stat st;
    int r = follow ? stat(p, &st) : lstat(p, &st);
    free(p);
    if (r != 0) return VT_LAST_STATUS();
    *kind = S_ISREG(st.st_mode) ? 1 : S_ISDIR(st.st_mode) ? 2 : S_ISLNK(st.st_mode) ? 4 : 3;
    *size = (uint64_t)st.st_size;
#if defined(__APPLE__)
    *mtime = (int64_t)st.st_mtimespec.tv_sec * 1000000000 + st.st_mtimespec.tv_nsec;
#else
    *mtime = (int64_t)st.st_mtim.tv_sec * 1000000000 + st.st_mtim.tv_nsec;
#endif
    *readonly = (st.st_mode & 0222) == 0;
    return VT_OK;
#endif
}

/* Moves the position of an open file. whence: 0 from the start, 1 from the
 * current position, 2 from the end. Stores the new position. */
int32_t vt_fs_seek(intptr_t h, int64_t offset, int32_t whence, uint64_t *pos) {
#if defined(_WIN32)
    LARGE_INTEGER d, np;
    d.QuadPart = offset;
    if (!SetFilePointerEx((HANDLE)h, d, &np, whence == 0 ? FILE_BEGIN : whence == 1 ? FILE_CURRENT : FILE_END)) return VT_LAST_STATUS();
    *pos = (uint64_t)np.QuadPart;
#else
    off_t r = lseek((int)h, (off_t)offset, whence == 0 ? SEEK_SET : whence == 1 ? SEEK_CUR : SEEK_END);
    if (r < 0) return VT_LAST_STATUS();
    *pos = (uint64_t)r;
#endif
    return VT_OK;
}

/* ---- std.env ---- */

/* Looks up an environment variable. Returns 1 and a malloc'd UTF-8 copy in
 * *out / *len when it is set, 0 otherwise. */
int32_t vt_env_get(const uint8_t *name, size_t n, uint8_t **out, size_t *len) {
#if defined(_WIN32)
    wchar_t *w = vt_wide(name, n);
    if (!w || n == 0) { free(w); return 0; }
    SetLastError(0);
    DWORD need = GetEnvironmentVariableW(w, NULL, 0);
    if (need == 0) {
        /* 0 is returned both for an unset variable and for an empty value. */
        DWORD err = GetLastError();
        free(w);
        if (err == ERROR_ENVVAR_NOT_FOUND) return 0;
        *out = (uint8_t *)malloc(1);
        if (!*out) vt_panic_cstr("out of memory", __FILE__, __LINE__);
        *len = 0;
        return 1;
    }
    wchar_t *v = (wchar_t *)malloc((size_t)need * sizeof(wchar_t));
    if (!v) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    DWORD got = GetEnvironmentVariableW(w, v, need);
    free(w);
    if (got == 0 && GetLastError() == ERROR_ENVVAR_NOT_FOUND) { free(v); return 0; }
    *out = vt_narrow(v, got, len);
    free(v);
    return 1;
#else
    char *k = vt_cpath(name, n);
    if (!k) return 0;
    const char *v = getenv(k);
    free(k);
    if (!v) return 0;
    size_t l = strlen(v);
    uint8_t *copy = (uint8_t *)malloc(l + 1);
    if (!copy) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    memcpy(copy, v, l);
    *out = copy;
    *len = l;
    return 1;
#endif
}

/* Sets (or with `remove`, deletes) an environment variable of this process. */
int32_t vt_env_set(const uint8_t *name, size_t n, const uint8_t *value, size_t vn, bool remove) {
    if (n == 0 || memchr(name, '=', n)) return VT_E_INVALID;
#if defined(_WIN32)
    wchar_t *k = vt_wide(name, n), *v = remove ? NULL : vt_wide(value, vn);
    if (!k || (!remove && !v)) { free(k); free(v); return VT_E_INVALID; }
    BOOL ok = SetEnvironmentVariableW(k, remove ? NULL : v);
    DWORD e = GetLastError();
    free(k);
    free(v);
    return ok || (remove && e == ERROR_ENVVAR_NOT_FOUND) ? VT_OK : vt_os_status(e);
#else
    char *k = vt_cpath(name, n), *v = remove ? NULL : vt_cpath(value, vn);
    if (!k || (!remove && !v)) { free(k); free(v); return VT_E_INVALID; }
    int r = remove ? unsetenv(k) : setenv(k, v, 1);
    int e = errno;
    free(k);
    free(v);
    return r == 0 ? VT_OK : vt_os_status(e);
#endif
}

/* The current working directory as malloc'd UTF-8. */
int32_t vt_env_current_dir(uint8_t **out, size_t *len) {
#if defined(_WIN32)
    DWORD need = GetCurrentDirectoryW(0, NULL);
    if (need == 0) return VT_LAST_STATUS();
    wchar_t *w = (wchar_t *)malloc((size_t)need * sizeof(wchar_t));
    if (!w) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    DWORD got = GetCurrentDirectoryW(need, w);
    if (got == 0 || got >= need) { free(w); return VT_LAST_STATUS(); }
    *out = vt_narrow(w, got, len);
    free(w);
    return VT_OK;
#else
    size_t cap = 256;
    for (;;) {
        char *buf = (char *)malloc(cap);
        if (!buf) vt_panic_cstr("out of memory", __FILE__, __LINE__);
        if (getcwd(buf, cap)) {
            *out = (uint8_t *)buf;
            *len = strlen(buf);
            return VT_OK;
        }
        int e = errno;
        free(buf);
        if (e != ERANGE) return vt_os_status(e);
        cap *= 2;
    }
#endif
}

int32_t vt_env_set_current_dir(const uint8_t *path, size_t n) {
#if defined(_WIN32)
    wchar_t *w = vt_wide(path, n);
    if (!w) return VT_E_INVALID;
    BOOL ok = SetCurrentDirectoryW(w);
    DWORD e = GetLastError();
    free(w);
    return ok ? VT_OK : vt_os_status(e);
#else
    char *p = vt_cpath(path, n);
    if (!p) return VT_E_INVALID;
    int r = chdir(p);
    int e = errno;
    free(p);
    return r == 0 ? VT_OK : vt_os_status(e);
#endif
}

/* ---- std.process ---- */

uint32_t vt_process_id(void) {
#if defined(_WIN32)
    return (uint32_t)GetCurrentProcessId();
#else
    return (uint32_t)getpid();
#endif
}

#if defined(_WIN32)
/* Appends `arg` to a command line, quoted the way CommandLineToArgvW and the
 * Microsoft C runtime split it again. */
static void vt_cmd_append(wchar_t **buf, size_t *len, size_t *cap, const wchar_t *arg) {
    size_t alen = wcslen(arg);
    size_t need = *len + alen * 2 + 4;
    if (need > *cap) {
        while (*cap < need) *cap *= 2;
        wchar_t *nb = (wchar_t *)realloc(*buf, *cap * sizeof(wchar_t));
        if (!nb) vt_panic_cstr("out of memory", __FILE__, __LINE__);
        *buf = nb;
    }
    wchar_t *b = *buf;
    if (*len > 0) b[(*len)++] = L' ';
    bool quote = alen == 0 || wcspbrk(arg, L" \t\n\v\"") != NULL;
    if (!quote) {
        memcpy(b + *len, arg, alen * sizeof(wchar_t));
        *len += alen;
        return;
    }
    b[(*len)++] = L'"';
    size_t slashes = 0;
    for (size_t i = 0; i < alen; i++) {
        wchar_t c = arg[i];
        if (c == L'\\') { slashes++; b[(*len)++] = c; continue; }
        if (c == L'"') {
            /* Double the backslashes before a quote, then escape the quote. */
            for (size_t k = 0; k < slashes; k++) b[(*len)++] = L'\\';
            b[(*len)++] = L'\\';
        }
        slashes = 0;
        b[(*len)++] = c;
    }
    for (size_t k = 0; k < slashes; k++) b[(*len)++] = L'\\';
    b[(*len)++] = L'"';
}
#endif

/* Runs program 0 of the argc (pointer, length) strings with the rest as
 * arguments, searching PATH, waits for it
 * and stores its exit status in *code (on POSIX, 128 + n if signal n ended
 * it). The child inherits standard input, output and error. */
int32_t vt_process_run(const uint8_t *const *ptrs, const size_t *lens, size_t argc, int32_t *code) {
    if (argc == 0) return VT_E_INVALID;
#if defined(_WIN32)
    size_t cap = 256, len = 0;
    wchar_t *cmd = (wchar_t *)malloc(cap * sizeof(wchar_t));
    if (!cmd) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    for (size_t i = 0; i < argc; i++) {
        wchar_t *w = vt_wide(ptrs[i], lens[i]);
        if (!w) { free(cmd); return VT_E_INVALID; }
        vt_cmd_append(&cmd, &len, &cap, w);
        free(w);
    }
    cmd[len] = 0;
    STARTUPINFOW si;
    PROCESS_INFORMATION pi;
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    fflush(stdout);
    BOOL ok = CreateProcessW(NULL, cmd, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi);
    DWORD e = GetLastError();
    free(cmd);
    if (!ok) return vt_os_status(e);
    WaitForSingleObject(pi.hProcess, INFINITE);
    DWORD status = 1;
    GetExitCodeProcess(pi.hProcess, &status);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
    *code = (int32_t)status;
    return VT_OK;
#else
    char **args = (char **)calloc(argc + 1, sizeof(char *));
    if (!args) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    int32_t status = VT_OK;
    for (size_t i = 0; i < argc; i++) {
        args[i] = vt_cpath(ptrs[i], lens[i]);
        if (!args[i]) { status = VT_E_INVALID; break; }
    }
    pid_t pid = 0;
    if (status == VT_OK) {
        fflush(stdout);
        int r = posix_spawnp(&pid, args[0], NULL, NULL, args, environ);
        if (r != 0) status = vt_os_status(r);
    }
    for (size_t i = 0; i < argc; i++) free(args[i]);
    free(args);
    if (status != VT_OK) return status;
    int ws = 0;
    while (waitpid(pid, &ws, 0) < 0) {
        if (errno != EINTR) return VT_LAST_STATUS();
    }
    if (WIFEXITED(ws)) *code = WEXITSTATUS(ws);
    else if (WIFSIGNALED(ws)) *code = 128 + WTERMSIG(ws);
    else *code = 1;
    return VT_OK;
#endif
}

#if defined(_WIN32)
typedef struct {
    HANDLE pipe;
    uint8_t *data;
    size_t len, cap;
    const uint8_t *input;
    size_t input_len;
} vt_pipe_job;

static DWORD WINAPI vt_pipe_reader(LPVOID arg) {
    vt_pipe_job *j = (vt_pipe_job *)arg;
    uint8_t chunk[8192];
    DWORD got = 0;
    while (ReadFile(j->pipe, chunk, sizeof chunk, &got, NULL) && got > 0) vt_buf_push(&j->data, &j->cap, &j->len, chunk, got, false);
    return 0;
}

static DWORD WINAPI vt_pipe_writer(LPVOID arg) {
    vt_pipe_job *j = (vt_pipe_job *)arg;
    size_t done = 0;
    while (done < j->input_len) {
        DWORD part = j->input_len - done > 0x10000000 ? 0x10000000 : (DWORD)(j->input_len - done), wrote = 0;
        if (!WriteFile(j->pipe, j->input + done, part, &wrote, NULL)) break; /* the program stopped reading */
        done += wrote;
    }
    CloseHandle(j->pipe);
    return 0;
}
#endif

/* Like vt_process_run, but the child reads `input` as its standard input and
 * its standard output and error are collected into malloc'd buffers (free
 * with vt_rt_free_buffer). */
int32_t vt_process_output(const uint8_t *const *ptrs, const size_t *lens, size_t argc, const uint8_t *input, size_t input_len, int32_t *code, uint8_t **out, size_t *out_len, uint8_t **err, size_t *err_len) {
    if (argc == 0) return VT_E_INVALID;
    size_t out_cap = 0, err_cap = 0;
    *out = NULL;
    *err = NULL;
    *out_len = 0;
    *err_len = 0;
#if defined(_WIN32)
    size_t cap = 256, len = 0;
    wchar_t *cmd = (wchar_t *)malloc(cap * sizeof(wchar_t));
    if (!cmd) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    for (size_t i = 0; i < argc; i++) {
        wchar_t *w = vt_wide(ptrs[i], lens[i]);
        if (!w) { free(cmd); return VT_E_INVALID; }
        vt_cmd_append(&cmd, &len, &cap, w);
        free(w);
    }
    cmd[len] = 0;
    /* Three pipes; only the child's ends are inherited. */
    SECURITY_ATTRIBUTES sa = {sizeof sa, NULL, TRUE};
    HANDLE in_r, in_w, out_r, out_w, err_r, err_w;
    if (!CreatePipe(&in_r, &in_w, &sa, 0)) { free(cmd); return VT_LAST_STATUS(); }
    if (!CreatePipe(&out_r, &out_w, &sa, 0)) { CloseHandle(in_r); CloseHandle(in_w); free(cmd); return VT_LAST_STATUS(); }
    if (!CreatePipe(&err_r, &err_w, &sa, 0)) { CloseHandle(in_r); CloseHandle(in_w); CloseHandle(out_r); CloseHandle(out_w); free(cmd); return VT_LAST_STATUS(); }
    SetHandleInformation(in_w, HANDLE_FLAG_INHERIT, 0);
    SetHandleInformation(out_r, HANDLE_FLAG_INHERIT, 0);
    SetHandleInformation(err_r, HANDLE_FLAG_INHERIT, 0);
    STARTUPINFOW si;
    PROCESS_INFORMATION pi;
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdInput = in_r;
    si.hStdOutput = out_w;
    si.hStdError = err_w;
    BOOL ok = CreateProcessW(NULL, cmd, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi);
    DWORD e = GetLastError();
    free(cmd);
    CloseHandle(in_r);
    CloseHandle(out_w);
    CloseHandle(err_w);
    if (!ok) {
        CloseHandle(in_w);
        CloseHandle(out_r);
        CloseHandle(err_r);
        return vt_os_status(e);
    }
    vt_pipe_job oj = {out_r, NULL, 0, 0, NULL, 0}, ej = {err_r, NULL, 0, 0, NULL, 0}, ij = {in_w, NULL, 0, 0, input, input_len};
    HANDLE threads[2];
    threads[0] = CreateThread(NULL, 0, vt_pipe_reader, &ej, 0, NULL);
    threads[1] = CreateThread(NULL, 0, vt_pipe_writer, &ij, 0, NULL);
    if (!threads[0] || !threads[1]) vt_panic_cstr("could not start a thread", __FILE__, __LINE__);
    vt_pipe_reader(&oj);
    WaitForMultipleObjects(2, threads, TRUE, INFINITE);
    CloseHandle(threads[0]);
    CloseHandle(threads[1]);
    CloseHandle(out_r);
    CloseHandle(err_r);
    WaitForSingleObject(pi.hProcess, INFINITE);
    DWORD status = 1;
    GetExitCodeProcess(pi.hProcess, &status);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
    *code = (int32_t)status;
    *out = oj.data;
    *out_len = oj.len;
    *err = ej.data;
    *err_len = ej.len;
    (void)out_cap;
    (void)err_cap;
    return VT_OK;
#else
    char **args = (char **)calloc(argc + 1, sizeof(char *));
    if (!args) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    int32_t status = VT_OK;
    for (size_t i = 0; i < argc; i++) {
        args[i] = vt_cpath(ptrs[i], lens[i]);
        if (!args[i]) { status = VT_E_INVALID; break; }
    }
    /* Three pipes: [0] is the read end, [1] the write end. The parent's ends
     * are close-on-exec, so the child keeps only its copies on 0, 1 and 2. */
    int in_p[2] = {-1, -1}, out_p[2] = {-1, -1}, err_p[2] = {-1, -1};
    if (status == VT_OK && (pipe(in_p) != 0 || pipe(out_p) != 0 || pipe(err_p) != 0)) status = VT_LAST_STATUS();
    int fds[6] = {in_p[0], in_p[1], out_p[0], out_p[1], err_p[0], err_p[1]};
    for (int i = 0; i < 6; i++)
        if (fds[i] >= 0) fcntl(fds[i], F_SETFD, FD_CLOEXEC);
    pid_t pid = 0;
    if (status == VT_OK) {
        posix_spawn_file_actions_t fa;
        posix_spawn_file_actions_init(&fa);
        posix_spawn_file_actions_adddup2(&fa, in_p[0], 0);
        posix_spawn_file_actions_adddup2(&fa, out_p[1], 1);
        posix_spawn_file_actions_adddup2(&fa, err_p[1], 2);
        fflush(stdout);
        int r = posix_spawnp(&pid, args[0], &fa, NULL, args, environ);
        posix_spawn_file_actions_destroy(&fa);
        if (r != 0) status = vt_os_status(r);
    }
    for (size_t i = 0; i < argc; i++) free(args[i]);
    free(args);
    if (in_p[0] >= 0) close(in_p[0]);
    if (out_p[1] >= 0) close(out_p[1]);
    if (err_p[1] >= 0) close(err_p[1]);
    if (status != VT_OK) {
        if (in_p[1] >= 0) close(in_p[1]);
        if (out_p[0] >= 0) close(out_p[0]);
        if (err_p[0] >= 0) close(err_p[0]);
        return status;
    }
    /* A program that exits without reading all its input must not kill us
     * with SIGPIPE: block it while writing, then discard it if it came. */
    sigset_t pipe_set, old_set;
    sigemptyset(&pipe_set);
    sigaddset(&pipe_set, SIGPIPE);
    pthread_sigmask(SIG_BLOCK, &pipe_set, &old_set);
    sigset_t pending;
    sigpending(&pending);
    bool was_pending = sigismember(&pending, SIGPIPE);
    int in_fd = in_p[1];
    if (input_len == 0) {
        close(in_fd);
        in_fd = -1;
    } else {
        fcntl(in_fd, F_SETFL, fcntl(in_fd, F_GETFL) | O_NONBLOCK);
    }
    int out_fd = out_p[0], err_fd = err_p[0];
    size_t sent = 0;
    uint8_t chunk[8192];
    while (out_fd >= 0 || err_fd >= 0) {
        struct pollfd pf[3];
        int np = 0, wo = -1, we = -1, wi = -1;
        if (out_fd >= 0) { pf[np] = (struct pollfd){out_fd, POLLIN, 0}; wo = np++; }
        if (err_fd >= 0) { pf[np] = (struct pollfd){err_fd, POLLIN, 0}; we = np++; }
        if (in_fd >= 0) { pf[np] = (struct pollfd){in_fd, POLLOUT, 0}; wi = np++; }
        if (poll(pf, (nfds_t)np, -1) < 0) {
            if (errno == EINTR) continue;
            break;
        }
        if (wi >= 0 && pf[wi].revents) {
            ssize_t w = write(in_fd, input + sent, input_len - sent);
            if (w > 0) sent += (size_t)w;
            if ((w < 0 && errno != EAGAIN && errno != EINTR) || sent == input_len) {
                close(in_fd);
                in_fd = -1;
            }
        }
        int *fdp[2] = {&out_fd, &err_fd};
        int idx[2] = {wo, we};
        for (int k = 0; k < 2; k++) {
            if (idx[k] < 0 || !pf[idx[k]].revents) continue;
            ssize_t r = read(*fdp[k], chunk, sizeof chunk);
            if (r > 0) {
                if (k == 0) vt_buf_push(out, &out_cap, out_len, chunk, (size_t)r, false);
                else vt_buf_push(err, &err_cap, err_len, chunk, (size_t)r, false);
            } else if (r == 0 || (errno != EINTR && errno != EAGAIN)) {
                close(*fdp[k]);
                *fdp[k] = -1;
            }
        }
    }
    if (in_fd >= 0) close(in_fd);
    if (!was_pending) {
        struct timespec zero = {0, 0};
        sigpending(&pending);
        if (sigismember(&pending, SIGPIPE)) sigtimedwait(&pipe_set, NULL, &zero);
    }
    pthread_sigmask(SIG_SETMASK, &old_set, NULL);
    int ws = 0;
    while (waitpid(pid, &ws, 0) < 0) {
        if (errno != EINTR) return VT_LAST_STATUS();
    }
    if (WIFEXITED(ws)) *code = WEXITSTATUS(ws);
    else if (WIFSIGNALED(ws)) *code = 128 + WTERMSIG(ws);
    else *code = 1;
    return VT_OK;
#endif
}

/* ---- std.random ---- */

/* Fills buf with bytes from the operating system's cryptographic random
 * source. */
int32_t vt_random_fill(uint8_t *buf, size_t n) {
#if defined(_WIN32)
    /* RtlGenRandom, loaded at run time so nothing extra has to be linked. */
    typedef BOOLEAN(WINAPI * vt_gen_fn)(PVOID, ULONG);
    HMODULE m = LoadLibraryA("advapi32.dll");
    vt_gen_fn gen = m ? (vt_gen_fn)(void (*)(void))GetProcAddress(m, "SystemFunction036") : NULL;
    if (!gen) return VT_E_OTHER;
    while (n > 0) {
        ULONG part = n > 0x10000000 ? 0x10000000 : (ULONG)n;
        if (!gen(buf, part)) return VT_E_OTHER;
        buf += part;
        n -= part;
    }
    return VT_OK;
#else
    int fd = open("/dev/urandom", O_RDONLY | O_CLOEXEC);
    if (fd < 0) return VT_LAST_STATUS();
    while (n > 0) {
        ssize_t r = read(fd, buf, n);
        if (r < 0 && errno == EINTR) continue;
        if (r <= 0) {
            int32_t status = r < 0 ? VT_LAST_STATUS() : VT_E_OTHER;
            close(fd);
            return status;
        }
        buf += r;
        n -= (size_t)r;
    }
    close(fd);
    return VT_OK;
#endif
}

/* ---- std.time ---- */

uint64_t vt_time_monotonic_ns(void) {
#if defined(_WIN32)
    static LARGE_INTEGER freq;
    LARGE_INTEGER now;
    if (freq.QuadPart == 0) QueryPerformanceFrequency(&freq);
    QueryPerformanceCounter(&now);
    uint64_t q = (uint64_t)now.QuadPart, f = (uint64_t)freq.QuadPart;
    return (q / f) * 1000000000ull + (q % f) * 1000000000ull / f;
#else
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000000000ull + (uint64_t)ts.tv_nsec;
#endif
}

/* Nanoseconds since 1970-01-01 00:00:00 UTC. */
int64_t vt_time_unix_ns(void) {
#if defined(_WIN32)
    FILETIME ft;
    GetSystemTimePreciseAsFileTime(&ft);
    uint64_t t = ((uint64_t)ft.dwHighDateTime << 32) | ft.dwLowDateTime;
    /* 100 ns ticks since 1601-01-01. */
    return (int64_t)(t - 116444736000000000ull) * 100;
#else
    struct timespec ts;
    clock_gettime(CLOCK_REALTIME, &ts);
    return (int64_t)ts.tv_sec * 1000000000ll + (int64_t)ts.tv_nsec;
#endif
}

void vt_time_sleep_ns(uint64_t ns) {
#if defined(_WIN32)
    uint64_t ms = (ns + 999999) / 1000000;
    while (ms > 0) {
        DWORD chunk = ms > 0x7fffffffu ? 0x7fffffffu : (DWORD)ms;
        Sleep(chunk);
        ms -= chunk;
    }
#else
    struct timespec req, rem;
    req.tv_sec = (time_t)(ns / 1000000000ull);
    req.tv_nsec = (long)(ns % 1000000000ull);
    while (nanosleep(&req, &rem) != 0 && errno == EINTR) req = rem;
#endif
}

/* ---- std.system and std.thread ---- */

size_t vt_system_cpu_count(void) { return vt_cpu_count(); }

void vt_thread_yield(void) {
#if defined(_WIN32)
    SwitchToThread();
#else
    sched_yield();
#endif
}

uint64_t vt_thread_current_id(void) {
#if defined(_WIN32)
    return (uint64_t)GetCurrentThreadId();
#else
    return (uint64_t)(uintptr_t)pthread_self();
#endif
}

/* ---- std.sync ---- */

/* Mutexes live on the heap so the Vanta value that owns one can move. */
void *vt_sync_mutex_new(void) {
#if defined(_WIN32)
    SRWLOCK *m = (SRWLOCK *)malloc(sizeof *m);
    if (!m) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    InitializeSRWLock(m);
#else
    pthread_mutex_t *m = (pthread_mutex_t *)malloc(sizeof *m);
    if (!m) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    pthread_mutex_init(m, NULL);
#endif
    return m;
}

void vt_sync_mutex_lock(void *m) {
#if defined(_WIN32)
    AcquireSRWLockExclusive((SRWLOCK *)m);
#else
    pthread_mutex_lock((pthread_mutex_t *)m);
#endif
}

bool vt_sync_mutex_try_lock(void *m) {
#if defined(_WIN32)
    return TryAcquireSRWLockExclusive((SRWLOCK *)m) != 0;
#else
    return pthread_mutex_trylock((pthread_mutex_t *)m) == 0;
#endif
}

void vt_sync_mutex_unlock(void *m) {
#if defined(_WIN32)
    ReleaseSRWLockExclusive((SRWLOCK *)m);
#else
    pthread_mutex_unlock((pthread_mutex_t *)m);
#endif
}

void vt_sync_mutex_free(void *m) {
    if (!m) return;
#if !defined(_WIN32)
    pthread_mutex_destroy((pthread_mutex_t *)m);
#endif
    free(m);
}

/* Sequentially consistent atomics on 64-bit cells. */
int64_t vt_sync_atomic_load(int64_t *p) { return __atomic_load_n(p, __ATOMIC_SEQ_CST); }
void vt_sync_atomic_store(int64_t *p, int64_t v) { __atomic_store_n(p, v, __ATOMIC_SEQ_CST); }
int64_t vt_sync_atomic_add(int64_t *p, int64_t v) { return __atomic_fetch_add(p, v, __ATOMIC_SEQ_CST); }
int64_t vt_sync_atomic_swap(int64_t *p, int64_t v) { return __atomic_exchange_n(p, v, __ATOMIC_SEQ_CST); }
bool vt_sync_atomic_cas(int64_t *p, int64_t expected, int64_t desired) {
    return __atomic_compare_exchange_n(p, &expected, desired, false, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST);
}
size_t vt_sync_atomic_load_u(size_t *p) { return __atomic_load_n(p, __ATOMIC_SEQ_CST); }
void vt_sync_atomic_store_u(size_t *p, size_t v) { __atomic_store_n(p, v, __ATOMIC_SEQ_CST); }
size_t vt_sync_atomic_add_u(size_t *p, size_t v) { return __atomic_fetch_add(p, v, __ATOMIC_SEQ_CST); }
size_t vt_sync_atomic_sub_u(size_t *p, size_t v) { return __atomic_fetch_sub(p, v, __ATOMIC_SEQ_CST); }
size_t vt_sync_atomic_swap_u(size_t *p, size_t v) { return __atomic_exchange_n(p, v, __ATOMIC_SEQ_CST); }
bool vt_sync_atomic_cas_u(size_t *p, size_t expected, size_t desired) {
    return __atomic_compare_exchange_n(p, &expected, desired, false, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST);
}

/* ---- std.net ----
 * Windows: ws2_32.dll is loaded on first use, so programs that do not use
 * std.net need no extra library. */

#if defined(_WIN32)
typedef SOCKET vt_socket;
#define VT_BAD_SOCKET INVALID_SOCKET

static struct {
    int (WSAAPI *startup)(WORD, LPWSADATA);
    int (WSAAPI *last_error)(void);
    SOCKET (WSAAPI *socket)(int, int, int);
    int (WSAAPI *bind)(SOCKET, const struct sockaddr *, int);
    int (WSAAPI *listen)(SOCKET, int);
    SOCKET (WSAAPI *accept)(SOCKET, struct sockaddr *, int *);
    int (WSAAPI *connect)(SOCKET, const struct sockaddr *, int);
    int (WSAAPI *recv)(SOCKET, char *, int, int);
    int (WSAAPI *send)(SOCKET, const char *, int, int);
    int (WSAAPI *closesocket)(SOCKET);
    int (WSAAPI *shutdown)(SOCKET, int);
    int (WSAAPI *getsockname)(SOCKET, struct sockaddr *, int *);
    int (WSAAPI *setsockopt)(SOCKET, int, int, const char *, int);
    int (WSAAPI *getaddrinfo)(PCSTR, PCSTR, const ADDRINFOA *, PADDRINFOA *);
    void (WSAAPI *freeaddrinfo)(PADDRINFOA);
} vt_ws;
static volatile LONG vt_ws_state; /* 0 not loaded, 1 loading, 2 ready, 3 failed */

static bool vt_net_init(void) {
    LONG s = InterlockedCompareExchange(&vt_ws_state, 1, 0);
    if (s == 0) {
        HMODULE m = LoadLibraryA("ws2_32.dll");
        bool ok = m != NULL;
#define VT_WS_LOAD(field, name) if (ok) { *(FARPROC *)&vt_ws.field = GetProcAddress(m, name); ok = vt_ws.field != NULL; }
        VT_WS_LOAD(startup, "WSAStartup")
        VT_WS_LOAD(last_error, "WSAGetLastError")
        VT_WS_LOAD(socket, "socket")
        VT_WS_LOAD(bind, "bind")
        VT_WS_LOAD(listen, "listen")
        VT_WS_LOAD(accept, "accept")
        VT_WS_LOAD(connect, "connect")
        VT_WS_LOAD(recv, "recv")
        VT_WS_LOAD(send, "send")
        VT_WS_LOAD(closesocket, "closesocket")
        VT_WS_LOAD(shutdown, "shutdown")
        VT_WS_LOAD(getsockname, "getsockname")
        VT_WS_LOAD(setsockopt, "setsockopt")
        VT_WS_LOAD(getaddrinfo, "getaddrinfo")
        VT_WS_LOAD(freeaddrinfo, "freeaddrinfo")
#undef VT_WS_LOAD
        WSADATA data;
        if (ok) ok = vt_ws.startup(MAKEWORD(2, 2), &data) == 0;
        InterlockedExchange(&vt_ws_state, ok ? 2 : 3);
        return ok;
    }
    while (s == 1) {
        Sleep(0);
        s = InterlockedCompareExchange(&vt_ws_state, 1, 1);
    }
    return s == 2;
}
#define VT_SOCK_ERR() (vt_ws.last_error())
#define VT_SOCK(fn) vt_ws.fn
#else
typedef int vt_socket;
#define VT_BAD_SOCKET (-1)
static bool vt_net_init(void) { return true; }
#define VT_SOCK_ERR() (errno)
#define VT_SOCK(fn) fn
#endif

/* Network status codes: 0 ok, 1 connection refused, 2 address in use,
 * 3 address not available, 4 host not found, 5 connection reset,
 * 6 timed out, 7 permission denied, 8 invalid input, 9 network library
 * unavailable, 1000 + n other OS error n. */
static int32_t vt_net_status(int e) {
#if defined(_WIN32)
    switch (e) {
    case WSAECONNREFUSED: return 1;
    case WSAEADDRINUSE: return 2;
    case WSAEADDRNOTAVAIL: return 3;
    case WSAECONNRESET: case WSAECONNABORTED: case WSAESHUTDOWN: return 5;
    case WSAETIMEDOUT: return 6;
    case WSAEACCES: return 7;
    case WSAEINVAL: return 8;
    default: return 1000 + e;
    }
#else
    switch (e) {
    case ECONNREFUSED: return 1;
    case EADDRINUSE: return 2;
    case EADDRNOTAVAIL: return 3;
    case ECONNRESET: case ECONNABORTED: case EPIPE: return 5;
    case ETIMEDOUT: return 6;
    case EACCES: case EPERM: return 7;
    case EINVAL: return 8;
    default: return 1000 + e;
    }
#endif
}

static void vt_net_close_socket(vt_socket s) {
#if defined(_WIN32)
    VT_SOCK(closesocket)(s);
#else
    close(s);
#endif
}

/* Resolves an IPv4 address for host:port. */
static int32_t vt_net_resolve(const uint8_t *host, size_t n, uint16_t port, bool passive, struct addrinfo **out) {
    char h[256], p[8];
    if (n >= sizeof h || memchr(host, 0, n)) return 8;
    memcpy(h, host, n);
    h[n] = 0;
    snprintf(p, sizeof p, "%u", (unsigned)port);
    struct addrinfo hints;
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_INET;
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_protocol = IPPROTO_TCP;
    if (passive) hints.ai_flags = AI_PASSIVE;
    if (VT_SOCK(getaddrinfo)(n ? h : NULL, p, &hints, out) != 0) return 4;
    return 0;
}

int32_t vt_net_listen(const uint8_t *host, size_t n, uint16_t port, int32_t backlog, intptr_t *out) {
    if (!vt_net_init()) return 9;
    struct addrinfo *ai = NULL;
    int32_t st = vt_net_resolve(host, n, port, true, &ai);
    if (st) return st;
    vt_socket s = VT_SOCK(socket)(ai->ai_family, ai->ai_socktype, ai->ai_protocol);
    if (s == VT_BAD_SOCKET) { st = vt_net_status(VT_SOCK_ERR()); VT_SOCK(freeaddrinfo)(ai); return st; }
#if !defined(_WIN32)
    int one = 1;
    setsockopt(s, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one);
#endif
    if (VT_SOCK(bind)(s, ai->ai_addr, (int)ai->ai_addrlen) != 0 || VT_SOCK(listen)(s, backlog > 0 ? backlog : 128) != 0) {
        st = vt_net_status(VT_SOCK_ERR());
        vt_net_close_socket(s);
        VT_SOCK(freeaddrinfo)(ai);
        return st;
    }
    VT_SOCK(freeaddrinfo)(ai);
    *out = (intptr_t)s;
    return 0;
}

int32_t vt_net_accept(intptr_t listener, intptr_t *out) {
    vt_socket s;
    for (;;) {
        s = VT_SOCK(accept)((vt_socket)listener, NULL, NULL);
        if (s != VT_BAD_SOCKET) break;
#if !defined(_WIN32)
        if (errno == EINTR || errno == ECONNABORTED) continue;
#endif
        return vt_net_status(VT_SOCK_ERR());
    }
    *out = (intptr_t)s;
    return 0;
}

int32_t vt_net_connect(const uint8_t *host, size_t n, uint16_t port, intptr_t *out) {
    if (!vt_net_init()) return 9;
    if (n == 0) return 8;
    struct addrinfo *ai = NULL;
    int32_t st = vt_net_resolve(host, n, port, false, &ai);
    if (st) return st;
    st = 4;
    for (struct addrinfo *a = ai; a; a = a->ai_next) {
        vt_socket s = VT_SOCK(socket)(a->ai_family, a->ai_socktype, a->ai_protocol);
        if (s == VT_BAD_SOCKET) { st = vt_net_status(VT_SOCK_ERR()); continue; }
        if (VT_SOCK(connect)(s, a->ai_addr, (int)a->ai_addrlen) == 0) {
            VT_SOCK(freeaddrinfo)(ai);
            *out = (intptr_t)s;
            return 0;
        }
        st = vt_net_status(VT_SOCK_ERR());
        vt_net_close_socket(s);
    }
    VT_SOCK(freeaddrinfo)(ai);
    return st;
}

int32_t vt_net_recv(intptr_t s, uint8_t *buf, size_t cap, size_t *got) {
    int chunk = cap > 0x40000000u ? 0x40000000 : (int)cap;
    for (;;) {
        long r = (long)VT_SOCK(recv)((vt_socket)s, (char *)buf, chunk, 0);
        if (r >= 0) { *got = (size_t)r; return 0; }
#if !defined(_WIN32)
        if (errno == EINTR) continue;
#endif
        return vt_net_status(VT_SOCK_ERR());
    }
}

int32_t vt_net_send(intptr_t s, const uint8_t *buf, size_t len, size_t *sent) {
    int chunk = len > 0x40000000u ? 0x40000000 : (int)len;
#if defined(MSG_NOSIGNAL)
    int flags = MSG_NOSIGNAL; /* a closed peer is an error, not SIGPIPE */
#else
    int flags = 0;
#endif
    for (;;) {
        long r = (long)VT_SOCK(send)((vt_socket)s, (const char *)buf, chunk, flags);
        if (r >= 0) { *sent = (size_t)r; return 0; }
#if !defined(_WIN32)
        if (errno == EINTR) continue;
#endif
        return vt_net_status(VT_SOCK_ERR());
    }
}

/* how: 0 stop reading, 1 stop writing, 2 both. */
int32_t vt_net_shutdown(intptr_t s, int32_t how) {
    return VT_SOCK(shutdown)((vt_socket)s, how) == 0 ? 0 : vt_net_status(VT_SOCK_ERR());
}

void vt_net_close(intptr_t s) { vt_net_close_socket((vt_socket)s); }

int32_t vt_net_local_port(intptr_t s, uint16_t *port) {
    struct sockaddr_in a;
#if defined(_WIN32)
    int len = sizeof a;
#else
    socklen_t len = sizeof a;
#endif
    memset(&a, 0, sizeof a);
    if (VT_SOCK(getsockname)((vt_socket)s, (struct sockaddr *)&a, &len) != 0) return vt_net_status(VT_SOCK_ERR());
    /* sin_port is in network byte order (big endian); avoid ntohs, which
     * would make every Windows program import ws2_32. */
    const uint8_t *pb = (const uint8_t *)&a.sin_port;
    *port = (uint16_t)((pb[0] << 8) | pb[1]);
    return 0;
}

int32_t vt_net_set_nodelay(intptr_t s, bool on) {
    int v = on ? 1 : 0;
    return VT_SOCK(setsockopt)((vt_socket)s, IPPROTO_TCP, TCP_NODELAY, (const char *)&v, sizeof v) == 0 ? 0 : vt_net_status(VT_SOCK_ERR());
}

#else /* VT_WEB */

/* ---- the browser (VT_WEB) ----
 * The playground runs one program at a time in a WebAssembly sandbox:
 *   - std.fs uses an in-memory file system that lasts while the program runs
 *   - std.env sees no variables; the current directory is "/"
 *   - std.process cannot start programs; std.net cannot connect
 *   - std.sync works (there is only one thread)
 * Status codes are those of the native runtime above. */

#include <time.h>
#if !defined(CLOCK_MONOTONIC)
#define CLOCK_MONOTONIC 1 /* the WASI clock id */
#endif

enum {
    VT_OK = 0,
    VT_E_NOT_FOUND = 1,
    VT_E_PERMISSION = 2,
    VT_E_EXISTS = 3,
    VT_E_INVALID = 4,
    VT_E_OTHER = 1000
};
/* "Operation not supported" (ENOTSUP on Linux), for things a browser cannot do. */
#define VT_E_UNSUPPORTED (VT_E_OTHER + 95)

/* ---- std.fs: files in memory ---- */

typedef struct {
    char *path;      /* NULL for a free slot */
    bool dir;
    uint8_t *data;
    size_t len, cap;
} vt_web_file;

typedef struct {
    int file;        /* index into vt_web_files; -1 for a free handle */
    size_t pos;
    bool append, can_read, can_write;
} vt_web_handle;

#define VT_WEB_MAX_FILES 256
#define VT_WEB_MAX_HANDLES 64
static vt_web_file vt_web_files[VT_WEB_MAX_FILES];
static vt_web_handle vt_web_handles[VT_WEB_MAX_HANDLES];
static bool vt_web_ready;

static void vt_web_init(void) {
    if (vt_web_ready) return;
    vt_web_ready = true;
    for (int i = 0; i < VT_WEB_MAX_HANDLES; i++) vt_web_handles[i].file = -1;
}

/* Paths are compared as written, without a leading "./" or "/". */
static char *vt_web_path(const uint8_t *p, size_t n) {
    if (memchr(p, 0, n)) return NULL;
    while (n >= 2 && p[0] == '.' && p[1] == '/') { p += 2; n -= 2; }
    while (n >= 1 && p[0] == '/') { p++; n--; }
    while (n > 1 && p[n - 1] == '/') n--;
    char *s = (char *)malloc(n + 1);
    if (!s) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    memcpy(s, p, n);
    s[n] = 0;
    return s;
}

static int vt_web_find(const char *path) {
    for (int i = 0; i < VT_WEB_MAX_FILES; i++)
        if (vt_web_files[i].path && strcmp(vt_web_files[i].path, path) == 0) return i;
    return -1;
}

static int vt_web_add(char *path, bool dir) {
    for (int i = 0; i < VT_WEB_MAX_FILES; i++) {
        if (!vt_web_files[i].path) {
            vt_web_files[i] = (vt_web_file){path, dir, NULL, 0, 0};
            return i;
        }
    }
    return -1;
}

static vt_web_handle *vt_web_handle_of(intptr_t h) {
    vt_web_init();
    if (h < 0 || h >= VT_WEB_MAX_HANDLES || vt_web_handles[h].file < 0) return NULL;
    return &vt_web_handles[h];
}

/* Modes: 0 read, 1 write (create or truncate), 2 append (create),
 * 3 create a new file (fails if it exists), 4 read and write (must exist). */
int32_t vt_fs_open(const uint8_t *path, size_t n, int32_t mode, intptr_t *out) {
    vt_web_init();
    if (mode < 0 || mode > 4) return VT_E_INVALID;
    char *p = vt_web_path(path, n);
    if (!p || !*p) { free(p); return VT_E_INVALID; }
    int f = vt_web_find(p);
    if (f >= 0 && vt_web_files[f].dir) { free(p); return VT_E_PERMISSION; }
    if (f < 0 && (mode == 0 || mode == 4)) { free(p); return VT_E_NOT_FOUND; }
    if (f >= 0 && mode == 3) { free(p); return VT_E_EXISTS; }
    if (f < 0) {
        f = vt_web_add(p, false);
        if (f < 0) { free(p); return VT_E_OTHER + 28; /* no space */ }
    } else {
        free(p);
    }
    if (mode == 1) vt_web_files[f].len = 0;
    for (int h = 0; h < VT_WEB_MAX_HANDLES; h++) {
        if (vt_web_handles[h].file < 0) {
            vt_web_handles[h] = (vt_web_handle){f, 0, mode == 2, mode == 0 || mode == 4, mode != 0};
            *out = h;
            return VT_OK;
        }
    }
    return VT_E_OTHER + 24; /* too many open files */
}

int32_t vt_fs_read(intptr_t h, uint8_t *buf, size_t cap, size_t *got) {
    vt_web_handle *hd = vt_web_handle_of(h);
    if (!hd || !hd->can_read) return VT_E_INVALID;
    vt_web_file *f = &vt_web_files[hd->file];
    size_t n = hd->pos < f->len ? f->len - hd->pos : 0;
    if (n > cap) n = cap;
    if (n) memcpy(buf, f->data + hd->pos, n);
    hd->pos += n;
    *got = n;
    return VT_OK;
}

int32_t vt_fs_write(intptr_t h, const uint8_t *buf, size_t len, size_t *wrote) {
    vt_web_handle *hd = vt_web_handle_of(h);
    if (!hd || !hd->can_write) return VT_E_INVALID;
    vt_web_file *f = &vt_web_files[hd->file];
    if (hd->append) hd->pos = f->len;
    size_t end = hd->pos + len;
    if (end > f->cap) {
        size_t cap = f->cap ? f->cap : 64;
        while (cap < end) cap *= 2;
        uint8_t *d = (uint8_t *)realloc(f->data, cap);
        if (!d) vt_panic_cstr("out of memory", __FILE__, __LINE__);
        f->data = d;
        f->cap = cap;
    }
    if (hd->pos > f->len) memset(f->data + f->len, 0, hd->pos - f->len);
    memcpy(f->data + hd->pos, buf, len);
    hd->pos = end;
    if (end > f->len) f->len = end;
    *wrote = len;
    return VT_OK;
}

int32_t vt_fs_close(intptr_t h) {
    vt_web_handle *hd = vt_web_handle_of(h);
    if (!hd) return VT_E_INVALID;
    hd->file = -1;
    return VT_OK;
}

int32_t vt_fs_sync(intptr_t h) { return vt_web_handle_of(h) ? VT_OK : VT_E_INVALID; }

int32_t vt_fs_size(intptr_t h, uint64_t *out) {
    vt_web_handle *hd = vt_web_handle_of(h);
    if (!hd) return VT_E_INVALID;
    *out = vt_web_files[hd->file].len;
    return VT_OK;
}

/* 0 missing, 1 file, 2 directory. */
int32_t vt_fs_kind(const uint8_t *path, size_t n) {
    vt_web_init();
    char *p = vt_web_path(path, n);
    if (!p) return 0;
    int f = *p ? vt_web_find(p) : -2;
    free(p);
    if (f == -2) return 2; /* the root */
    if (f < 0) return 0;
    return vt_web_files[f].dir ? 2 : 1;
}

static bool vt_web_in_use(int f) {
    for (int h = 0; h < VT_WEB_MAX_HANDLES; h++)
        if (vt_web_handles[h].file == f) return true;
    return false;
}

static void vt_web_drop(int f) {
    free(vt_web_files[f].path);
    free(vt_web_files[f].data);
    vt_web_files[f] = (vt_web_file){0};
}

int32_t vt_fs_remove_file(const uint8_t *path, size_t n) {
    vt_web_init();
    char *p = vt_web_path(path, n);
    if (!p) return VT_E_INVALID;
    int f = vt_web_find(p);
    free(p);
    if (f < 0) return VT_E_NOT_FOUND;
    if (vt_web_files[f].dir) return VT_E_PERMISSION;
    if (vt_web_in_use(f)) return VT_E_PERMISSION;
    vt_web_drop(f);
    return VT_OK;
}

int32_t vt_fs_remove_dir(const uint8_t *path, size_t n) {
    vt_web_init();
    char *p = vt_web_path(path, n);
    if (!p) return VT_E_INVALID;
    int f = vt_web_find(p);
    size_t len = strlen(p);
    if (f < 0 || !vt_web_files[f].dir) { free(p); return f < 0 ? VT_E_NOT_FOUND : VT_E_INVALID; }
    for (int i = 0; i < VT_WEB_MAX_FILES; i++) {
        const char *q = vt_web_files[i].path;
        if (q && strncmp(q, p, len) == 0 && q[len] == '/') { free(p); return VT_E_OTHER + 39; /* not empty */ }
    }
    free(p);
    vt_web_drop(f);
    return VT_OK;
}

int32_t vt_fs_create_dir(const uint8_t *path, size_t n) {
    vt_web_init();
    char *p = vt_web_path(path, n);
    if (!p || !*p) { free(p); return VT_E_INVALID; }
    if (vt_web_find(p) >= 0) { free(p); return VT_E_EXISTS; }
    if (vt_web_add(p, true) < 0) { free(p); return VT_E_OTHER + 28; }
    return VT_OK;
}

int32_t vt_fs_rename(const uint8_t *from, size_t fn, const uint8_t *to, size_t tn) {
    vt_web_init();
    char *a = vt_web_path(from, fn);
    char *b = vt_web_path(to, tn);
    if (!a || !b || !*b) { free(a); free(b); return VT_E_INVALID; }
    int f = vt_web_find(a);
    free(a);
    if (f < 0) { free(b); return VT_E_NOT_FOUND; }
    int g = vt_web_find(b);
    if (g >= 0 && g != f) {
        if (vt_web_files[g].dir || vt_web_in_use(g)) { free(b); return VT_E_PERMISSION; }
        vt_web_drop(g);
    }
    free(vt_web_files[f].path);
    vt_web_files[f].path = b;
    return VT_OK;
}

/* The names directly inside a directory, each followed by a NUL byte. */
int32_t vt_fs_list_dir(const uint8_t *path, size_t n, uint8_t **out, size_t *len) {
    vt_web_init();
    char *p = vt_web_path(path, n);
    if (!p) return VT_E_INVALID;
    int d = *p ? vt_web_find(p) : -2;
    if (d == -1 || (d >= 0 && !vt_web_files[d].dir)) { free(p); return d == -1 ? VT_E_NOT_FOUND : VT_E_INVALID; }
    size_t plen = strlen(p), cap = 0, used = 0;
    uint8_t *buf = NULL;
    for (int i = 0; i < VT_WEB_MAX_FILES; i++) {
        const char *q = vt_web_files[i].path;
        if (!q) continue;
        const char *name = q;
        if (plen) {
            if (strncmp(q, p, plen) != 0 || q[plen] != '/') continue;
            name = q + plen + 1;
        }
        if (!*name || strchr(name, '/')) continue; /* deeper down */
        size_t nl = strlen(name);
        if (used + nl + 1 > cap) {
            cap = (used + nl + 1) * 2;
            uint8_t *nb = (uint8_t *)realloc(buf, cap);
            if (!nb) vt_panic_cstr("out of memory", __FILE__, __LINE__);
            buf = nb;
        }
        memcpy(buf + used, name, nl + 1);
        used += nl + 1;
    }
    free(p);
    *out = buf;
    *len = used;
    return VT_OK;
}

/* kind: 1 file, 2 directory. Files have no times or permissions here. */
int32_t vt_fs_stat(const uint8_t *path, size_t n, int32_t follow, int32_t *kind, uint64_t *size, int64_t *mtime, int32_t *readonly) {
    (void)follow;
    vt_web_init();
    char *p = vt_web_path(path, n);
    if (!p) return VT_E_INVALID;
    int f = *p ? vt_web_find(p) : -2;
    free(p);
    if (f == -1) return VT_E_NOT_FOUND;
    *kind = f == -2 || vt_web_files[f].dir ? 2 : 1;
    *size = *kind == 1 ? vt_web_files[f].len : 0;
    *mtime = 0;
    *readonly = 0;
    return VT_OK;
}

int32_t vt_fs_seek(intptr_t h, int64_t offset, int32_t whence, uint64_t *pos) {
    vt_web_handle *hd = vt_web_handle_of(h);
    if (!hd) return VT_E_INVALID;
    int64_t base = whence == 0 ? 0 : whence == 1 ? (int64_t)hd->pos : (int64_t)vt_web_files[hd->file].len;
    if (base + offset < 0) return VT_E_INVALID;
    hd->pos = (size_t)(base + offset);
    *pos = hd->pos;
    return VT_OK;
}

/* ---- std.env ---- */

int32_t vt_env_get(const uint8_t *name, size_t n, uint8_t **out, size_t *len) {
    (void)name; (void)n; (void)out; (void)len;
    return 0; /* not set */
}

int32_t vt_env_set(const uint8_t *name, size_t n, const uint8_t *value, size_t vn, bool remove) {
    (void)name; (void)n; (void)value; (void)vn; (void)remove;
    return VT_E_UNSUPPORTED;
}

int32_t vt_env_current_dir(uint8_t **out, size_t *len) {
    uint8_t *s = (uint8_t *)malloc(2);
    if (!s) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    s[0] = '/';
    s[1] = 0;
    *out = s;
    *len = 1;
    return VT_OK;
}

int32_t vt_env_set_current_dir(const uint8_t *path, size_t n) {
    (void)path; (void)n;
    return VT_E_UNSUPPORTED;
}

/* ---- std.process ---- */

uint32_t vt_process_id(void) { return 1; }

int32_t vt_process_run(const uint8_t *const *ptrs, const size_t *lens, size_t argc, int32_t *code) {
    (void)ptrs; (void)lens; (void)argc; (void)code;
    return VT_E_UNSUPPORTED;
}

int32_t vt_process_output(const uint8_t *const *ptrs, const size_t *lens, size_t argc, const uint8_t *input, size_t input_len, int32_t *code, uint8_t **out, size_t *out_len, uint8_t **err, size_t *err_len) {
    (void)ptrs; (void)lens; (void)argc; (void)input; (void)input_len; (void)code;
    *out = *err = NULL;
    *out_len = *err_len = 0;
    return VT_E_UNSUPPORTED;
}

/* ---- std.random: the page's crypto.getRandomValues, through WASI ---- */

__attribute__((import_module("wasi_snapshot_preview1"), import_name("random_get")))
extern int32_t vt_wasi_random_get(uint8_t *buf, size_t n);

int32_t vt_random_fill(uint8_t *buf, size_t n) {
    return vt_wasi_random_get(buf, n) == 0 ? VT_OK : VT_E_OTHER;
}

/* ---- std.time ---- */

uint64_t vt_time_monotonic_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000000000u + (uint64_t)ts.tv_nsec;
}

int64_t vt_time_unix_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_REALTIME, &ts);
    return (int64_t)ts.tv_sec * 1000000000 + (int64_t)ts.tv_nsec;
}

/* There is nothing else to run while waiting, so sleeping waits on the clock. */
void vt_time_sleep_ns(uint64_t ns) {
    uint64_t end = vt_time_monotonic_ns() + ns;
    while (vt_time_monotonic_ns() < end) {}
}

/* ---- std.system and std.thread ---- */

size_t vt_system_cpu_count(void) { return 1; }
void vt_thread_yield(void) {}
uint64_t vt_thread_current_id(void) { return 1; }

/* ---- std.sync: one thread, so plain memory operations are atomic ---- */

void *vt_sync_mutex_new(void) {
    bool *m = (bool *)calloc(1, sizeof(bool));
    if (!m) vt_panic_cstr("out of memory", __FILE__, __LINE__);
    return m;
}
/* Locking a held mutex with one thread can never succeed: report the deadlock. */
void vt_sync_mutex_lock(void *m) {
    if (*(bool *)m) vt_panic_cstr("deadlock: the mutex is already locked by this thread", __FILE__, __LINE__);
    *(bool *)m = true;
}
bool vt_sync_mutex_try_lock(void *m) {
    if (*(bool *)m) return false;
    *(bool *)m = true;
    return true;
}
void vt_sync_mutex_unlock(void *m) { *(bool *)m = false; }
void vt_sync_mutex_free(void *m) { free(m); }

int64_t vt_sync_atomic_load(int64_t *p) { return *p; }
void vt_sync_atomic_store(int64_t *p, int64_t v) { *p = v; }
int64_t vt_sync_atomic_add(int64_t *p, int64_t v) { int64_t o = *p; *p = (int64_t)((uint64_t)o + (uint64_t)v); return o; }
int64_t vt_sync_atomic_swap(int64_t *p, int64_t v) { int64_t o = *p; *p = v; return o; }
bool vt_sync_atomic_cas(int64_t *p, int64_t expected, int64_t desired) {
    if (*p != expected) return false;
    *p = desired;
    return true;
}
size_t vt_sync_atomic_load_u(size_t *p) { return *p; }
void vt_sync_atomic_store_u(size_t *p, size_t v) { *p = v; }
size_t vt_sync_atomic_add_u(size_t *p, size_t v) { size_t o = *p; *p = o + v; return o; }
size_t vt_sync_atomic_sub_u(size_t *p, size_t v) { size_t o = *p; *p = o - v; return o; }
size_t vt_sync_atomic_swap_u(size_t *p, size_t v) { size_t o = *p; *p = v; return o; }
bool vt_sync_atomic_cas_u(size_t *p, size_t expected, size_t desired) {
    if (*p != expected) return false;
    *p = desired;
    return true;
}

/* ---- std.net: not available in the browser ---- */

int32_t vt_net_listen(const uint8_t *host, size_t n, uint16_t port, int32_t backlog, intptr_t *out) {
    (void)host; (void)n; (void)port; (void)backlog; (void)out;
    return VT_E_UNSUPPORTED;
}
int32_t vt_net_accept(intptr_t listener, intptr_t *out) { (void)listener; (void)out; return VT_E_UNSUPPORTED; }
int32_t vt_net_connect(const uint8_t *host, size_t n, uint16_t port, intptr_t *out) {
    (void)host; (void)n; (void)port; (void)out;
    return VT_E_UNSUPPORTED;
}
int32_t vt_net_recv(intptr_t s, uint8_t *buf, size_t cap, size_t *got) { (void)s; (void)buf; (void)cap; (void)got; return VT_E_UNSUPPORTED; }
int32_t vt_net_send(intptr_t s, const uint8_t *buf, size_t len, size_t *sent) { (void)s; (void)buf; (void)len; (void)sent; return VT_E_UNSUPPORTED; }
int32_t vt_net_shutdown(intptr_t s, int32_t how) { (void)s; (void)how; return VT_E_UNSUPPORTED; }
int32_t vt_net_local_port(intptr_t s, uint16_t *port) { (void)s; (void)port; return VT_E_UNSUPPORTED; }
int32_t vt_net_set_nodelay(intptr_t s, bool on) { (void)s; (void)on; return VT_E_UNSUPPORTED; }
void vt_net_close(intptr_t s) { (void)s; }

#endif /* VT_WEB */
