/* Vanta runtime interface, included by every generated C file.
 *
 * Written for GCC and Clang (C11 with statement expressions and
 * __builtin_*_overflow). VT_PORTABLE replaces the builtins with plain C, for
 * smaller compilers such as xcc/wcc, which the browser playground uses to
 * compile to WebAssembly.
 */
#ifndef VANTA_RT_H
#define VANTA_RT_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>

#if !defined(VT_FREESTANDING)
#include <math.h>
#endif

#if defined(__XCC) && !defined(VT_PORTABLE)
#define VT_PORTABLE 1
#endif

#if defined(VT_PORTABLE)
#define VT_UNLIKELY(x) (x)
/* Overflow checks in plain C: compute the wrapped result, then compare signs. */
#define VT_ADD_OVF(T, U, MIN, a, b, r) \
    (*(r) = (T)(U)((uint64_t)(U)(a) + (uint64_t)(U)(b)), \
     ((T)-1 < 0) ? ((((a) < 0) == ((b) < 0)) && ((*(r) < 0) != ((a) < 0))) : (*(r) < (a)))
#define VT_SUB_OVF(T, U, MIN, a, b, r) \
    (*(r) = (T)(U)((uint64_t)(U)(a) - (uint64_t)(U)(b)), \
     ((T)-1 < 0) ? ((((a) < 0) != ((b) < 0)) && ((*(r) < 0) != ((a) < 0))) : ((a) < (b)))
#define VT_MUL_OVF(T, U, MIN, a, b, r) \
    (*(r) = (T)(U)((uint64_t)(U)(a) * (uint64_t)(U)(b)), \
     (a) != 0 && (((T)-1 < 0 && (a) == (T)-1 && (b) == (T)(MIN)) || *(r) / (a) != (b)))
#else
#define VT_UNLIKELY(x) __builtin_expect(!!(x), 0)
#define VT_ADD_OVF(T, U, MIN, a, b, r) __builtin_add_overflow(a, b, r)
#define VT_SUB_OVF(T, U, MIN, a, b, r) __builtin_sub_overflow(a, b, r)
#define VT_MUL_OVF(T, U, MIN, a, b, r) __builtin_mul_overflow(a, b, r)
#endif

#define VT_NORETURN __attribute__((noreturn))
#define VT_COLD __attribute__((cold, noinline))
#if defined(VT_PORTABLE)
#define VT_PRAGMA(x)
#else
#define VT_PRAGMA(x) _Pragma(#x)
#endif
#define VT_MAX_WORKERS 64
#if defined(VT_PORTABLE)
/* 32-bit targets have smaller pointers than the compiler's model; not checked. */
#define VT_LAYOUT(T, size, align) extern int vt_layout_not_checked
#else
#define VT_LAYOUT(T, size, align) \
    _Static_assert(sizeof(T) == (size) && _Alignof(T) == (align), "layout of " #T " differs from the compiler's model")
#endif

#if defined(VT_FREESTANDING)
static inline double fmod(double a, double b) { return __builtin_fmod(a, b); }
static inline float fmodf(float a, float b) { return __builtin_fmodf(a, b); }
#endif

typedef struct { uint8_t unused; } vt_unit;

typedef struct {
    const uint8_t *ptr;
    size_t len;
} vt_str;

typedef struct vt_task vt_task;

typedef struct {
    const char *name;
    void (*run)(void);
} vt_test_case;

/* ---- panics ---- */
#if defined(VT_FREESTANDING)
/* Without an operating system there is nowhere to report a panic: it traps. */
static inline VT_NORETURN void vt_panic_cstr(const char *msg, const char *file, int line) { (void)msg; (void)file; (void)line; __builtin_trap(); }
static inline VT_NORETURN void vt_panic_str(vt_str msg, const char *file, int line) { (void)msg; (void)file; (void)line; __builtin_trap(); }
static inline VT_NORETURN void vt_panic_unreachable(const char *file, int line) { (void)file; (void)line; __builtin_trap(); }
static inline VT_NORETURN void vt_panic_overflow(const char *what, const char *file, int line) { (void)what; (void)file; (void)line; __builtin_trap(); }
static inline VT_NORETURN void vt_panic_bounds(size_t index, size_t len, const char *file, int line) { (void)index; (void)len; (void)file; (void)line; __builtin_trap(); }
static inline VT_NORETURN void vt_assert_fail(const char *cond, vt_str msg, const char *file, int line) { (void)cond; (void)msg; (void)file; (void)line; __builtin_trap(); }
static inline VT_NORETURN void vt_contract_fail(const char *clause, const char *file, int line) { (void)clause; (void)file; (void)line; __builtin_trap(); }
#else
VT_NORETURN VT_COLD void vt_panic_cstr(const char *msg, const char *file, int line);
VT_NORETURN VT_COLD void vt_panic_str(vt_str msg, const char *file, int line);
VT_NORETURN VT_COLD void vt_panic_unreachable(const char *file, int line);
VT_NORETURN VT_COLD void vt_panic_overflow(const char *what, const char *file, int line);
VT_NORETURN VT_COLD void vt_panic_bounds(size_t index, size_t len, const char *file, int line);
VT_NORETURN VT_COLD void vt_assert_fail(const char *cond, vt_str msg, const char *file, int line);
VT_NORETURN VT_COLD void vt_contract_fail(const char *clause, const char *file, int line);
#endif

/* Functions that Vanta code reaches through `extern` declarations are only
 * declared here for the runtime itself; generated code declares them from
 * the Vanta signatures. */
#if defined(VT_RT_IMPL)
void *vt_alloc(size_t size, size_t align);
void *vt_realloc(void *old, size_t old_size, size_t new_size, size_t align);
void vt_free(void *p, size_t size, size_t align);
void vt_copy(void *dst, const void *src, size_t n);
#endif

/* ---- process ---- */
void vt_rt_init(int argc, char **argv);
int vt_main_failed(void);
int vt_test_main(const vt_test_case *tests, size_t count, int argc, char **argv);

/* ---- tasks and parallel loops ---- */
vt_task *vt_task_spawn(void (*fn)(void *), const void *args, size_t size, size_t result_offset);
void vt_task_join(vt_task *t);
void *vt_task_result(vt_task *t);
void vt_task_free(vt_task *t);
size_t vt_parallel_workers(size_t count);
void vt_parallel_for(size_t count, size_t workers, void (*fn)(void *ctx, size_t lo, size_t hi, size_t worker), void *ctx);

/* ---- strings ---- */
static inline bool vt_str_eq(vt_str a, vt_str b) {
    return a.len == b.len && (a.len == 0 || memcmp(a.ptr, b.ptr, a.len) == 0);
}

static inline int vt_str_cmp(vt_str a, vt_str b) {
    size_t n = a.len < b.len ? a.len : b.len;
    int c = n ? memcmp(a.ptr, b.ptr, n) : 0;
    if (c != 0) return c < 0 ? -1 : 1;
    return a.len < b.len ? -1 : (a.len > b.len ? 1 : 0);
}

bool vt_utf8_valid(const uint8_t *p, size_t n);

/* Decodes the character at *pos (the string is valid UTF-8) and advances *pos. */
static inline uint32_t vt_utf8_next(vt_str s, size_t *pos) {
    const uint8_t *p = s.ptr + *pos;
    uint32_t c = p[0];
    if (c < 0x80) { *pos += 1; return c; }
    if (c < 0xE0) { *pos += 2; return ((c & 0x1F) << 6) | (p[1] & 0x3F); }
    if (c < 0xF0) { *pos += 3; return ((c & 0x0F) << 12) | ((uint32_t)(p[1] & 0x3F) << 6) | (p[2] & 0x3F); }
    *pos += 4;
    return ((c & 0x07) << 18) | ((uint32_t)(p[1] & 0x3F) << 12) | ((uint32_t)(p[2] & 0x3F) << 6) | (p[3] & 0x3F);
}

/* ---- bounds ---- */
static inline size_t vt_bounds(size_t i, size_t len, const char *file, int line) {
    if (VT_UNLIKELY(i >= len)) { vt_panic_bounds(i, len, file, line); }
    return i;
}

#define VT_SPAN_AT(s, i) \
    ({ __typeof__(s) vt_s_ = (s); size_t vt_i_ = (i); \
       if (VT_UNLIKELY(vt_i_ >= vt_s_.len)) { vt_panic_bounds(vt_i_, vt_s_.len, __FILE__, __LINE__); } \
       &vt_s_.ptr[vt_i_]; })

static inline void vt_check_slice(const uint8_t *p, size_t lo, size_t hi, size_t len, const char *file, int line) {
    (void)p;
    if (VT_UNLIKELY(lo > hi || hi > len)) {
        if (lo > hi) vt_panic_cstr("slice start is after its end", file, line);
        vt_panic_bounds(hi, len + 1, file, line);
    }
}

static inline void vt_check_str_slice(const uint8_t *p, size_t lo, size_t hi, size_t len, const char *file, int line) {
    vt_check_slice(p, lo, hi, len, file, line);
    /* Both ends must fall on character boundaries. */
    if ((lo < len && (p[lo] & 0xC0) == 0x80) || (hi < len && (p[hi] & 0xC0) == 0x80))
        vt_panic_cstr("string slice is not on a character boundary", file, line);
}

/* ---- checked conversions ---- */
/* From a signed type: the value must lie in [lo, hi]. */
static inline int64_t vt_range_s(int64_t v, int64_t lo, int64_t hi, const char *file, int line) {
    if (VT_UNLIKELY(v < lo || v > hi)) { vt_panic_cstr("integer conversion out of range", file, line); }
    return v;
}

/* From an unsigned type: the value must be at most hi. */
static inline uint64_t vt_range_u(uint64_t v, uint64_t hi, const char *file, int line) {
    if (VT_UNLIKELY(v > hi)) { vt_panic_cstr("integer conversion out of range", file, line); }
    return v;
}

static inline int64_t vt_float_to_s(double v, double lo, double hi, const char *file, int line) {
    if (VT_UNLIKELY(!(v > lo && v < hi))) { vt_panic_cstr("float to integer conversion out of range", file, line); }
    return (int64_t)v;
}

static inline uint64_t vt_float_to_u(double v, double lo, double hi, const char *file, int line) {
    if (VT_UNLIKELY(!(v > lo && v < hi))) { vt_panic_cstr("float to integer conversion out of range", file, line); }
    return (uint64_t)v;
}

static inline uint32_t vt_int_to_char(int64_t v, const char *file, int line) {
    if (v < 0 || v > 0x10FFFF || (v >= 0xD800 && v <= 0xDFFF)) vt_panic_cstr("not a valid character", file, line);
    return (uint32_t)v;
}

/* ---- checked integer arithmetic ---- */
#define VT_INT_OPS(S, T, U, BITS, MIN)                                                             \
    static inline T vt_add_##S(T a, T b, const char *f, int l) {                                    \
        T r; if (VT_UNLIKELY(VT_ADD_OVF(T, U, MIN, a, b, &r))) { vt_panic_overflow("addition", f, l); } return r; } \
    static inline T vt_sub_##S(T a, T b, const char *f, int l) {                                    \
        T r; if (VT_UNLIKELY(VT_SUB_OVF(T, U, MIN, a, b, &r))) { vt_panic_overflow("subtraction", f, l); } return r; } \
    static inline T vt_mul_##S(T a, T b, const char *f, int l) {                                    \
        T r; if (VT_UNLIKELY(VT_MUL_OVF(T, U, MIN, a, b, &r))) { vt_panic_overflow("multiplication", f, l); } return r; } \
    static inline T vt_div_##S(T a, T b, const char *f, int l) {                                    \
        if (VT_UNLIKELY(b == 0)) { vt_panic_cstr("division by zero", f, l); }                   \
        if ((T)-1 < 0 && a == (T)(MIN) && b == (T)-1) vt_panic_overflow("division", f, l);           \
        return (T)(a / b); }                                                                        \
    static inline T vt_rem_##S(T a, T b, const char *f, int l) {                                    \
        if (VT_UNLIKELY(b == 0)) { vt_panic_cstr("remainder by zero", f, l); }                  \
        if ((T)-1 < 0 && a == (T)(MIN) && b == (T)-1) return 0;                                      \
        return (T)(a % b); }                                                                        \
    static inline T vt_neg_##S(T a, const char *f, int l) {                                         \
        T r; if (VT_UNLIKELY(VT_SUB_OVF(T, U, MIN, (T)0, a, &r))) { vt_panic_overflow("negation", f, l); } return r; } \
    static inline T vt_addw_##S(T a, T b) { return (T)((U)a + (U)b); }                              \
    static inline T vt_subw_##S(T a, T b) { return (T)((U)a - (U)b); }                              \
    static inline T vt_mulw_##S(T a, T b) { return (T)((U)a * (U)b); }                              \
    static inline T vt_shl_##S(T a, uint64_t n, const char *f, int l) {                             \
        if (VT_UNLIKELY(n >= BITS)) { vt_panic_overflow("shift", f, l); } return (T)((U)a << n); } \
    static inline T vt_shr_##S(T a, uint64_t n, const char *f, int l) {                             \
        if (VT_UNLIKELY(n >= BITS)) { vt_panic_overflow("shift", f, l); } return (T)(a >> n); }

VT_INT_OPS(i8, int8_t, uint8_t, 8, INT8_MIN)
VT_INT_OPS(i16, int16_t, uint16_t, 16, INT16_MIN)
VT_INT_OPS(i32, int32_t, uint32_t, 32, INT32_MIN)
VT_INT_OPS(i64, int64_t, uint64_t, 64, INT64_MIN)
VT_INT_OPS(isize, intptr_t, uintptr_t, 64, INTPTR_MIN)
VT_INT_OPS(u8, uint8_t, uint8_t, 8, 0)
VT_INT_OPS(u16, uint16_t, uint16_t, 16, 0)
VT_INT_OPS(u32, uint32_t, uint32_t, 32, 0)
VT_INT_OPS(u64, uint64_t, uint64_t, 64, 0)
VT_INT_OPS(usize, size_t, size_t, 64, 0)

#endif
