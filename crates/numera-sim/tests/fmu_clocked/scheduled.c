/* A small FMI 3.0 Scheduled Execution FMU, written for the tests of the FMU block.
 *
 *   vr 10 tick   input clock, constant interval 0.5 s (from 0), priority 1
 *   vr 11 go     input clock, triggered (from an input of the block), priority 0
 *   vr 12 later  input clock, countdown: each tick of `go` sets it 0.25 s ahead, priority 2
 *   vr 13 out    output clock, ticks with every second tick of `tick`
 *   vr 14 fast   input clock, constant interval 0.3 s, shift 0.05 s, priority 3
 *   vr 15 vary   input clock, changing: ticks at 0, then after 0.1, 0.2, 0.3 ... s (the FMU gives
 *                the interval after each of its ticks), priority 4
 *   vr 16 set    input clock, fixed, its interval not in the description: the importer sets it
 *                in Initialization Mode (fmi3SetIntervalDecimal), priority 5
 *   vr 0  u      Float64 input,  clocked by tick
 *   vr 1  n      Int32   output, clocked by tick: the ticks of tick so far
 *   vr 2  s      Float64 output, clocked by tick: u at the last tick
 *   vr 3  g      Int32   output, clocked by go: the ticks of go so far
 *   vr 4  l      Float64 output, clocked by later: the time of its last tick
 *   vr 5  m      Int32   output, clocked by out: the ticks of out so far
 *   vr 6  f      Int32   output, clocked by fast: the ticks of fast so far
 *   vr 7  v      Int32   output, clocked by vary: the ticks of vary so far
 *   vr 8  w      Int32   output, clocked by set: the ticks of set so far
 *
 * It follows the importer strictly: model partitions only after initialization, in time order,
 * at one time by priority, each periodic and countdown clock exactly at its times and none
 * missed, `later` only when set, and fmi3GetClock only after the FMU called clockUpdate; the
 * interval of `vary` asked once after each of its ticks (not before, and the first time after
 * its first tick), that of `set` set once, in Initialization Mode. 
 * Anything else is an error. */
#include <stdlib.h>
#include <stdbool.h>
#include <stddef.h>
#include <math.h>
#ifdef _WIN32
#define EXPORT __declspec(dllexport)
#else
#define EXPORT __attribute__((visibility("default")))
#endif

typedef void (*Log3)(void *, int, const char *, const char *);
typedef void (*Update)(void *);
typedef void (*Lock)(void);
typedef struct {
    double t0, last_t, u, s, l, later_at, vary_at, set_iv;
    int n, g, m, f, kt, kf, running, last_prio, out_unread, announced, later_changed, later_set, init;
    int v, w, vary_asked, vary_unknown, kw;
    void *env;
    Log3 log;
    Update update;
} C;

static int fail(C *c, const char *msg) {
    if (c->log) c->log(c->env, 3, "logStatusError", msg);
    return 3;
}
static double next_tick(C *c) { return c->t0 + 0.5 * c->kt; }
static double next_fast(C *c) { return c->t0 + 0.05 + 0.3 * c->kf; }
static int near(double a, double b) { return fabs(a - b) <= 1e-9; }
static double next_set(C *c) { return c->set_iv > 0 ? c->t0 + c->set_iv * c->kw : INFINITY; }

EXPORT const char *fmi3GetVersion(void) { return "3.0"; }
EXPORT void *fmi3InstantiateScheduledExecution(const char *name, const char *token, const char *res, bool vis, bool log, void *env, Log3 lm,
                                               Update update, Lock lock, Lock unlock) {
    (void)name; (void)token; (void)res; (void)vis; (void)log; (void)lock; (void)unlock;
    if (!update) return NULL;
    C *c = calloc(1, sizeof(C));
    if (!c) return NULL;
    c->env = env;
    c->log = lm;
    c->update = update;
    return c;
}
EXPORT void fmi3FreeInstance(void *p) { free(p); }
EXPORT int fmi3EnterInitializationMode(void *p, bool a, double tol, double t0, bool s, double stop) {
    (void)a; (void)tol; (void)s; (void)stop;
    C *c = p;
    c->t0 = c->last_t = c->vary_at = t0;
    c->vary_asked = 1;
    c->last_prio = -1;
    c->init = 1;
    return 0;
}
EXPORT int fmi3ExitInitializationMode(void *p) {
    C *c = p;
    if (!(c->set_iv > 0)) return fail(c, "the interval of `set` was not set in Initialization Mode");
    c->init = 0;
    c->running = 1;
    return 0;
}
EXPORT int fmi3SetIntervalDecimal(void *p, const unsigned *vr, size_t n, const double *iv) {
    C *c = p;
    for (size_t i = 0; i < n; ++i) {
        if (vr[i] != 16) return fail(c, "fmi3SetIntervalDecimal of a clock whose interval the importer does not set");
        if (!c->init) return fail(c, "fmi3SetIntervalDecimal of `set` outside Initialization Mode");
        if (c->set_iv > 0) return fail(c, "the interval of `set` set twice");
        if (!(iv[i] > 0)) return fail(c, "the interval of `set` must be positive");
        c->set_iv = iv[i];
    }
    return 0;
}
EXPORT int fmi3Terminate(void *p) { (void)p; return 0; }

EXPORT int fmi3ActivateModelPartition(void *p, unsigned vr, double t) {
    C *c = p;
    int prio = vr == 11 ? 0 : vr == 10 ? 1 : vr == 12 ? 2 : vr == 14 ? 3 : vr == 15 ? 4 : vr == 16 ? 5 : -1;
    if (!c->running) return fail(c, "a model partition activated during initialization");
    if (prio < 0) return fail(c, "fmi3ActivateModelPartition of a clock that is not an input clock");
    if (t < c->last_t - 1e-9) return fail(c, "model partitions activated out of time order");
    if (near(t, c->last_t) && c->last_prio >= 0 && prio < c->last_prio) return fail(c, "model partitions at one time out of priority order");
    if (t > next_tick(c) + 1e-9 && !(vr == 10 && near(t, next_tick(c)))) return fail(c, "a tick of `tick` was missed");
    if (t > next_fast(c) + 1e-9 && !(vr == 14 && near(t, next_fast(c)))) return fail(c, "a tick of `fast` was missed");
    if (c->later_set && t > c->later_at + 1e-9) return fail(c, "the countdown clock `later` was missed");
    if (c->vary_asked && t > c->vary_at + 1e-9) return fail(c, "a tick of `vary` was missed");
    if (t > next_set(c) + 1e-9) return fail(c, "a tick of `set` was missed");
    c->announced = 0;
    switch (vr) {
    case 10:
        if (!near(t, next_tick(c))) return fail(c, "`tick` activated at the wrong time");
        c->kt += 1;
        c->n += 1;
        c->s = c->u;
        if (c->n % 2 == 0) {
            c->m += 1;
            c->out_unread = 1;
            c->announced = 1;
            c->update(c->env);
        }
        break;
    case 14:
        if (!near(t, next_fast(c))) return fail(c, "`fast` activated at the wrong time");
        c->kf += 1;
        c->f += 1;
        break;
    case 11:
        c->g += 1;
        c->later_at = t + 0.25;
        c->later_set = 1;
        c->later_changed = 1;
        c->announced = 1;
        c->update(c->env);
        break;
    case 15:
        if (!c->vary_asked) return fail(c, "`vary` ticked before the importer asked its interval");
        if (!near(t, c->vary_at)) return fail(c, "`vary` activated at the wrong time");
        c->v += 1;
        c->vary_asked = 0;
        c->vary_unknown = 1;
        break;
    case 16:
        if (!near(t, next_set(c))) return fail(c, "`set` activated at the wrong time");
        c->kw += 1;
        c->w += 1;
        break;
    case 12:
        if (!c->later_set || !near(t, c->later_at)) return fail(c, "`later` activated when it was not set for this time");
        c->later_set = 0;
        c->l = t;
        break;
    }
    c->last_t = t;
    c->last_prio = prio;
    return 0;
}
EXPORT int fmi3GetClock(void *p, const unsigned *vr, size_t n, bool *on) {
    C *c = p;
    if (!c->announced) return fail(c, "fmi3GetClock without clockUpdate");
    for (size_t i = 0; i < n; ++i) {
        if (vr[i] != 13) return fail(c, "fmi3GetClock of a clock that is not an output clock");
        on[i] = c->out_unread;
        c->out_unread = 0;
    }
    return 0;
}
EXPORT int fmi3GetIntervalDecimal(void *p, const unsigned *vr, size_t n, double *iv, int *q) {
    C *c = p;
    for (size_t i = 0; i < n; ++i) {
        if (vr[i] == 15) {
            /* after each of its ticks, once: the next tick is 0.1 s times its ticks later */
            if (!c->vary_unknown) return fail(c, "the interval of `vary` asked when it did not tick");
            c->vary_unknown = 0;
            c->vary_asked = 1;
            iv[i] = 0.1 * c->v;
            c->vary_at = c->last_t + iv[i];
            q[i] = 2;
            continue;
        }
        if (vr[i] != 12) return fail(c, "fmi3GetIntervalDecimal of a clock that is neither countdown nor changing");
        /* fmi3IntervalChanged = 2 once after `go` set it, then fmi3IntervalUnchanged = 1 */
        q[i] = c->later_changed ? 2 : 1;
        iv[i] = 0.25;
        c->later_changed = 0;
    }
    return 0;
}
EXPORT int fmi3SetFloat64(void *p, const unsigned *vr, size_t n, const double *x, size_t nx) {
    C *c = p;
    (void)nx;
    for (size_t i = 0; i < n; ++i) {
        if (vr[i] != 0) return fail(c, "fmi3SetFloat64 of a variable that is not an input");
        c->u = x[i];
    }
    return 0;
}
EXPORT int fmi3GetFloat64(void *p, const unsigned *vr, size_t n, double *x, size_t nx) {
    C *c = p;
    (void)nx;
    for (size_t i = 0; i < n; ++i) {
        if (vr[i] == 2) x[i] = c->s;
        else if (vr[i] == 4) x[i] = c->l;
        else return fail(c, "fmi3GetFloat64 of a variable that is not an output");
    }
    return 0;
}
EXPORT int fmi3GetInt32(void *p, const unsigned *vr, size_t n, int *x, size_t nx) {
    C *c = p;
    (void)nx;
    for (size_t i = 0; i < n; ++i) {
        if (vr[i] == 1) x[i] = c->n;
        else if (vr[i] == 3) x[i] = c->g;
        else if (vr[i] == 5) x[i] = c->m;
        else if (vr[i] == 6) x[i] = c->f;
        else if (vr[i] == 7) x[i] = c->v;
        else if (vr[i] == 8) x[i] = c->w;
        else return fail(c, "fmi3GetInt32 of a variable that is not an output");
    }
    return 0;
}
EXPORT int fmi3SetInt32(void *p, const unsigned *vr, size_t n, const int *x, size_t nx) { (void)p; (void)vr; (void)x; (void)nx; return n ? 3 : 0; }
EXPORT int fmi3SetBoolean(void *p, const unsigned *vr, size_t n, const bool *x, size_t nx) { (void)p; (void)vr; (void)x; (void)nx; return n ? 3 : 0; }
EXPORT int fmi3GetBoolean(void *p, const unsigned *vr, size_t n, bool *x, size_t nx) { (void)p; (void)vr; (void)x; (void)nx; return n ? 3 : 0; }
