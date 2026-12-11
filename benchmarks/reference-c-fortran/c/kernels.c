/* Reference C implementations of the lamedh benchmark kernels.
 * Same algorithms and sizes as ../lisp/ and ../../tri-impl/kernels/.
 * Usage: kernels KERNEL REPS [setup-only] -> prints "KERNEL RESULT MEDIAN_NS MIN_NS".
 * setup-only runs everything except the kernel call (instruction-count baseline).
 * Sizes are read through volatile globals so no compiler can fold them. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

typedef long long i64;
static volatile i64 V_FIB = 32, V_ACKM = 3, V_ACKN = 8, V_TSUM = 10000000,
                    V_SIEVE = 1000000, V_SIEVE_REPS = 3, V_PREFIX = 1000000,
                    V_PREFIX_REPS = 3, V_MANDEL = 300, V_LISTS = 1000000,
                    V_LISTS_REPS = 3, V_MSORT = 100000, V_VEC = 65536,
                    V_VEC_REPS = 100;

#define NOINLINE __attribute__((noinline))

static i64 now_ns(void) {
  struct timespec t;
  clock_gettime(CLOCK_MONOTONIC, &t);
  return (i64)t.tv_sec * 1000000000LL + t.tv_nsec;
}

/* ---- calls ---------------------------------------------------------- */
NOINLINE static i64 fib(i64 n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
NOINLINE static i64 ack(i64 m, i64 n) {
  if (m == 0) return n + 1;
  if (n == 0) return ack(m - 1, 1);
  return ack(m - 1, ack(m, n - 1));
}
NOINLINE static i64 tsum(i64 n, i64 acc) { return n == 0 ? acc : tsum(n - 1, acc + n); }

/* ---- integer arrays ------------------------------------------------- */
NOINLINE static i64 sieve(i64 n) {
  i64 lim = n + 1, c = 0;
  i64 *a = malloc(sizeof(i64) * lim);
  for (i64 k = 0; k < lim; k++) a[k] = 0;
  for (i64 i = 2; i < lim; i++)
    if (a[i] == 0) {
      c++;
      for (i64 j = i * i; j < lim; j += i) a[j] = 1;
    }
  free(a);
  return c;
}
NOINLINE static i64 sieve_run(i64 reps) {
  i64 tot = 0;
  for (i64 r = 0; r < reps; r++) tot += sieve(V_SIEVE);
  return tot;
}
NOINLINE static i64 prefix_run(i64 n, i64 reps) {
  i64 *a = malloc(sizeof(i64) * n), tot = 0;
  for (i64 r = 0; r < reps; r++) {
    for (i64 i = 0; i < n; i++) a[i] = ((i + r) * 7) % 13;
    for (i64 i = 1; i < n; i++) a[i] = a[i] + a[i - 1];
    tot += a[n - 1];
  }
  free(a);
  return tot;
}

/* ---- floats ---------------------------------------------------------- */
NOINLINE static i64 mandel_iter(double cx, double cy) {
  double zx = 0.0, zy = 0.0, tx;
  i64 i = 0;
  while (i < 100 && zx * zx + zy * zy < 4.0) {
    tx = zx * zx - zy * zy + cx;
    zy = 2.0 * (zx * zy) + cy;
    zx = tx;
    i++;
  }
  return i;
}
NOINLINE static i64 mandel_run(i64 n) {
  i64 c = 0;
  double fn = (double)n;
  for (i64 y = 0; y < n; y++)
    for (i64 x = 0; x < n; x++)
      if (mandel_iter(2.5 * ((double)x / fn) - 2.0, 2.5 * ((double)y / fn) - 1.25) == 100) c++;
  return c;
}

/* Dot / saxpy: data a[k] = k mod 3, b[k] = k mod 2. Every partial sum is an
 * integer below 2^24, so results are exact in f32 and f64 under any
 * summation order (vectorized, reassociated or not). */
#define DOT(T, NAME)                                                     \
  NOINLINE static T NAME(const T *a, const T *b, i64 n, i64 reps) {      \
    T s = 0;                                                             \
    for (i64 r = 0; r < reps; r++)                                       \
      for (i64 i = 0; i < n; i++) s = s + a[i] * b[i];                   \
    return s;                                                            \
  }
DOT(double, dot64)
DOT(float, dot32)
/* saxpy is one streaming pass per (noinline) call, the reps loop outside it:
 * with the reps loop inside, icx/ifx interchange the loops (legal even under
 * strict IEEE, the per-element operation sequence is unchanged) and keep
 * y[i] in a register for all 100 passes, which is no longer a saxpy. */
#define SAXPY(T, NAME)                                                         \
  NOINLINE static void NAME##_pass(T *restrict y, const T *restrict x, T k, i64 n) { \
    for (i64 i = 0; i < n; i++) y[i] = k * x[i] + y[i];                        \
  }                                                                            \
  NOINLINE static T NAME(T *restrict y, const T *restrict x, T k, i64 n, i64 reps) { \
    for (i64 r = 0; r < reps; r++) NAME##_pass(y, x, k, n);                    \
    return y[7] + y[n / 2] + y[n - 1];                                         \
  }
SAXPY(double, saxpy64)
SAXPY(float, saxpy32)

/* ---- cons cells: bump arena, freed per run (a GC nursery's best case) -- */
typedef struct cell { i64 car; struct cell *cdr; } cell;
static cell *arena, *arena_top;
static inline cell *cons(i64 a, cell *d) { cell *c = arena_top++; c->car = a; c->cdr = d; return c; }
static void arena_reset(size_t cells) {
  if (!arena) arena = malloc(sizeof(cell) * cells);
  arena_top = arena;
}
NOINLINE static cell *build(i64 n, cell *acc) { while (n != 0) { acc = cons(n, acc); n--; } return acc; }
NOINLINE static cell *rev(cell *l, cell *acc) { while (l) { acc = cons(l->car, acc); l = l->cdr; } return acc; }
NOINLINE static i64 lists_run(i64 reps) {
  i64 tot = 0;
  for (i64 r = 0; r < reps; r++) {
    arena_reset(2 * V_LISTS + 16);
    tot += rev(build(V_LISTS, NULL), NULL)->car;
  }
  return tot;
}
static cell *gen(i64 n, i64 x, cell *acc) {
  while (n != 0) { acc = cons(x, acc); x = (x * 1664525 + 1013904223) % 4294967296LL; n--; }
  return acc;
}
/* split returns (a . b) as two out-params, same alternation as the Lisp */
static void split(cell *l, cell **oa, cell **ob) {
  cell *a = NULL, *b = NULL;
  while (l) { cell *t = cons(l->car, b); b = a; a = t; l = l->cdr; }
  /* Lisp: (split (cdr l) (cons (car l) b) a) */
  *oa = a; *ob = b;
}
static cell *merge(cell *a, cell *b) {
  cell *acc = NULL;
  for (;;) {
    if (!a) return rev(acc, b);
    if (!b) return rev(acc, a);
    if (b->car < a->car) { acc = cons(b->car, acc); b = b->cdr; }
    else { acc = cons(a->car, acc); a = a->cdr; }
  }
}
static cell *msort(cell *l) {
  if (!l || !l->cdr) return l;
  cell *a, *b;
  split(l, &a, &b);
  return merge(msort(a), msort(b));
}
static i64 check(cell *l) {
  i64 prev = 0, acc = 0;
  for (; l; l = l->cdr) {
    if (l->car < prev) return -1;
    prev = l->car;
    acc = (acc * 31 + l->car) % 1000000007;
  }
  return acc;
}
NOINLINE static i64 msort_run(void) {
  arena_reset(64 * V_MSORT); /* msort allocates ~n log n cells */
  return check(msort(gen(V_MSORT, 42, NULL)));
}

static double *A64, *B64; static float *A32, *B32;
static void vec_init(void) {
  i64 n = V_VEC;
  A64 = malloc(8 * n); B64 = malloc(8 * n); A32 = malloc(4 * n); B32 = malloc(4 * n);
}
static void vec_fill(void) {
  for (i64 k = 0; k < V_VEC; k++) { A64[k] = k % 3; B64[k] = k % 2; A32[k] = k % 3; B32[k] = k % 2; }
}

static int cmp(const void *x, const void *y) {
  i64 a = *(const i64 *)x, b = *(const i64 *)y;
  return (a > b) - (a < b);
}

int main(int argc, char **argv) {
  if (argc < 3) { fprintf(stderr, "usage: %s KERNEL REPS\n", argv[0]); return 2; }
  const char *k = argv[1];
  int reps = atoi(argv[2]);
  int setup_only = argc > 3 && !strcmp(argv[3], "setup-only");
  i64 *ts = malloc(sizeof(i64) * reps);
  char res[64] = "", prev[64] = "";
  vec_init();
  for (int r = 0; r < reps; r++) {
    if (!strncmp(k, "saxpy", 5) || !strncmp(k, "dot", 3)) vec_fill();
    i64 t0 = now_ns();
    if (setup_only) strcpy(res, "skip");
    else if (!strcmp(k, "fib")) snprintf(res, 64, "%lld", fib(V_FIB));
    else if (!strcmp(k, "ack")) snprintf(res, 64, "%lld", ack(V_ACKM, V_ACKN));
    else if (!strcmp(k, "tailsum")) snprintf(res, 64, "%lld", tsum(V_TSUM, 0));
    else if (!strcmp(k, "sieve")) snprintf(res, 64, "%lld", sieve_run(V_SIEVE_REPS));
    else if (!strcmp(k, "prefix")) snprintf(res, 64, "%lld", prefix_run(V_PREFIX, V_PREFIX_REPS));
    else if (!strcmp(k, "mandel")) snprintf(res, 64, "%lld", mandel_run(V_MANDEL));
    else if (!strcmp(k, "lists")) snprintf(res, 64, "%lld", lists_run(V_LISTS_REPS));
    else if (!strcmp(k, "msort")) snprintf(res, 64, "%lld", msort_run());
    else if (!strcmp(k, "dot64")) snprintf(res, 64, "%.1f", dot64(A64, B64, V_VEC, V_VEC_REPS));
    else if (!strcmp(k, "dot32")) snprintf(res, 64, "%.1f", (double)dot32(A32, B32, V_VEC, V_VEC_REPS));
    else if (!strcmp(k, "saxpy64")) snprintf(res, 64, "%.1f", saxpy64(B64, A64, 2.0, V_VEC, V_VEC_REPS));
    else if (!strcmp(k, "saxpy32")) snprintf(res, 64, "%.1f", (double)saxpy32(B32, A32, 2.0f, V_VEC, V_VEC_REPS));
    else { fprintf(stderr, "unknown kernel %s\n", k); return 2; }
    ts[r] = now_ns() - t0;
    if (r && strcmp(res, prev)) { fprintf(stderr, "result changed: %s vs %s\n", res, prev); return 1; }
    strcpy(prev, res);
  }
  qsort(ts, reps, sizeof(i64), cmp);
  printf("%s %s %lld %lld\n", k, res, ts[reps / 2], ts[0]);
  return 0;
}
