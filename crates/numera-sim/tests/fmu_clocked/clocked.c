/* A small FMI 3.0 Co-Simulation FMU with clocks, written for the tests of the FMU block.
 *
 *   vr 10 tick  input clock, constant interval 0.3 s, shift 0.1 s
 *   vr 11 big   output clock, ticks with every third tick of `tick`
 *   vr 0  u     Float64 input,  clocked by tick
 *   vr 1  n     Int32   output, clocked by tick: the ticks so far
 *   vr 2  s     Float64 output, clocked by tick: u at the last tick
 *   vr 3  x     Float64 output: the time (not clocked)
 *   vr 4  m     Int32   output, clocked by big: the ticks of big so far
 *   vr 12 vary  input clock, changing: ticks first at 0.05 s, then 0.2 s times its ticks after
 *               each tick (the FMU gives the interval, asked after the tick)
 *   vr 5  v     Int32   output, clocked by vary: the ticks of vary so far
 *   vr 13 later input clock, countdown: every second tick of `tick` sets it 0.15 s ahead
 *               (the importer asks for its interval in each event mode)
 *   vr 6  l     Float64 output, clocked by later: the time of its last tick
 *
 * It follows the importer strictly: fmi3SetClock only in event mode, a clocked variable set or
 * read only while its clock is active, no step past a tick of `tick` or `vary` and no tick
 * missed, the interval of `vary` asked in the event mode of each of its ticks (before step
 * mode, and never otherwise), `later` asked before step mode once set and ticked only then,
 * and fmi3DoStep only in step mode. Anything else is an error. */
#include <stdlib.h>
#include <stdbool.h>
#include <stddef.h>
#ifdef _WIN32
#define EXPORT __declspec(dllexport)
#else
#define EXPORT __attribute__((visibility("default")))
#endif

typedef void (*Log3)(void *, int, const char *, const char *);
typedef struct {
    double t, u, t0;
    int n, m, k, in_event, tick_on, big_on, big_unread, v, vary_on, vary_unasked;
    double vary_at, later_at, l;
    int later_set, later_told, later_on;
    void *env;
    Log3 log;
} C;

static int fail(C *c, const char *msg) {
    if (c->log) c->log(c->env, 3, "logStatusError", msg);
    return 3;
}
static double next_periodic(C *c) { return c->t0 + 0.1 + 0.3 * c->k; }
/* the next tick of either input clock (`vary` unknown while its interval is not asked) */
static double next_tick(C *c) {
    double a = next_periodic(c), b = c->vary_unasked ? 1e300 : c->vary_at;
    double l = c->later_set && c->later_told ? c->later_at : 1e300;
    if (b < a) a = b;
    return l < a ? l : a;
}

EXPORT const char *fmi3GetVersion(void) { return "3.0"; }
EXPORT void *fmi3InstantiateCoSimulation(const char *name, const char *token, const char *res, bool vis, bool log, bool ev, bool early,
                                         const unsigned *req, size_t nreq, void *env, Log3 lm, void *ic) {
    (void)name; (void)token; (void)res; (void)vis; (void)log; (void)early; (void)req; (void)nreq; (void)ic;
    if (!ev) return NULL; /* clocks need event mode */
    C *c = calloc(1, sizeof(C));
    if (!c) return NULL;
    c->env = env;
    c->log = lm;
    return c;
}
EXPORT void fmi3FreeInstance(void *p) { free(p); }
EXPORT int fmi3EnterInitializationMode(void *p, bool a, double tol, double t0, bool s, double stop) {
    (void)a; (void)tol; (void)s; (void)stop;
    C *c = p;
    c->t = c->t0 = t0;
    c->vary_at = t0 + 0.05;
    return 0;
}
EXPORT int fmi3ExitInitializationMode(void *p) { ((C *)p)->in_event = 1; return 0; }
EXPORT int fmi3Terminate(void *p) { (void)p; return 0; }
EXPORT int fmi3Reset(void *p) { (void)p; return 3; }
EXPORT int fmi3EnterEventMode(void *p) {
    C *c = p;
    c->in_event = 1;
    return 0;
}
EXPORT int fmi3EnterStepMode(void *p) {
    C *c = p;
    if (!c->in_event) return fail(c, "fmi3EnterStepMode outside event mode");
    if (c->vary_unasked) return fail(c, "step mode before the interval of `vary` was asked");
    if (c->later_set && !c->later_told) return fail(c, "step mode before the interval of `later` was asked");
    if (c->t >= next_tick(c) - 1e-9) return fail(c, "a tick of `tick` was missed");
    c->in_event = 0;
    return 0;
}
EXPORT int fmi3SetClock(void *p, const unsigned *vr, size_t n, const bool *on) {
    C *c = p;
    if (!c->in_event) return fail(c, "fmi3SetClock outside event mode");
    for (size_t i = 0; i < n; ++i) {
        if (vr[i] == 13) {
            if (!on[i]) continue;
            if (!c->later_set || !c->later_told || c->t < c->later_at - 1e-9 || c->t > c->later_at + 1e-9) return fail(c, "`later` set at the wrong time");
            c->later_set = 0;
            c->later_on = 1;
            c->l = c->t;
            continue;
        }
        if (vr[i] == 12) {
            if (!on[i]) continue;
            if (c->vary_unasked || c->t < c->vary_at - 1e-9 || c->t > c->vary_at + 1e-9) return fail(c, "`vary` set at the wrong time");
            c->vary_on = 1;
            c->vary_unasked = 1;
            c->v += 1;
            continue;
        }
        if (vr[i] != 10) return fail(c, "fmi3SetClock of a clock that is not an input clock");
        if (!on[i]) continue;
        if (c->t < next_periodic(c) - 1e-9 || c->t > next_periodic(c) + 1e-9) return fail(c, "`tick` set at the wrong time");
        c->tick_on = 1;
        c->k += 1;
        c->n += 1;
        if (c->n % 3 == 0) { c->big_on = 1; c->big_unread = 1; c->m += 1; }
        if (c->n % 2 == 0) { c->later_set = 1; c->later_told = 0; c->later_at = c->t + 0.15; }
    }
    return 0;
}
EXPORT int fmi3GetClock(void *p, const unsigned *vr, size_t n, bool *on) {
    C *c = p;
    if (!c->in_event) return fail(c, "fmi3GetClock outside event mode");
    for (size_t i = 0; i < n; ++i) {
        if (vr[i] != 11) return fail(c, "fmi3GetClock of a clock that is not an output clock");
        on[i] = c->big_unread;
        c->big_unread = 0;
    }
    return 0;
}
EXPORT int fmi3UpdateDiscreteStates(void *p, bool *need, bool *term, bool *nom, bool *val, bool *def, double *next) {
    C *c = p;
    if (!c->in_event) return fail(c, "fmi3UpdateDiscreteStates outside event mode");
    *need = false; *term = false; *nom = false; *val = c->tick_on || c->vary_on; *def = false; *next = 0.0;
    c->tick_on = 0;
    c->big_on = 0;
    c->vary_on = 0;
    c->later_on = 0;
    return 0;
}
EXPORT int fmi3GetIntervalDecimal(void *p, const unsigned *vr, size_t n, double *iv, int *q) {
    C *c = p;
    for (size_t i = 0; i < n; ++i) {
        if (vr[i] == 13) {
            if (!c->in_event) return fail(c, "the interval of `later` asked outside event mode");
            /* fmi3IntervalChanged once after it was set, then fmi3IntervalUnchanged */
            q[i] = c->later_set && !c->later_told ? 2 : 1;
            iv[i] = 0.15;
            c->later_told = 1;
            continue;
        }
        if (vr[i] != 12) return fail(c, "fmi3GetIntervalDecimal of a clock that is not changing");
        if (!c->in_event || !c->vary_unasked) return fail(c, "the interval of `vary` asked when it did not tick");
        c->vary_unasked = 0;
        iv[i] = 0.2 * c->v;
        q[i] = 2; /* fmi3IntervalChanged */
        c->vary_at = c->t + iv[i];
    }
    return 0;
}
EXPORT int fmi3DoStep(void *p, double t, double h, bool nosave, bool *ev, bool *term, bool *early, double *last) {
    C *c = p;
    (void)nosave;
    *ev = false; *term = false; *early = false;
    if (c->in_event) return fail(c, "fmi3DoStep in event mode");
    if (t + h > next_tick(c) + 1e-9) return fail(c, "fmi3DoStep past a tick of `tick`, `vary` or `later`");
    c->t = t + h;
    *last = c->t;
    return 0;
}
EXPORT int fmi3SetFloat64(void *p, const unsigned *vr, size_t n, const double *x, size_t nx) {
    C *c = p;
    (void)nx;
    for (size_t i = 0; i < n; ++i) {
        if (vr[i] != 0) return 3;
        if (!c->tick_on) return fail(c, "u set while `tick` is not active");
        c->u = x[i];
    }
    return 0;
}
EXPORT int fmi3GetFloat64(void *p, const unsigned *vr, size_t n, double *x, size_t nx) {
    C *c = p;
    (void)nx;
    for (size_t i = 0; i < n; ++i) {
        if (vr[i] == 2) {
            if (!c->tick_on) return fail(c, "s read while `tick` is not active");
            x[i] = c->u;
        } else if (vr[i] == 6) {
            if (!c->later_on) return fail(c, "l read while `later` is not active");
            x[i] = c->l;
        } else if (vr[i] == 3) x[i] = c->t;
        else return 3;
    }
    return 0;
}
EXPORT int fmi3GetInt32(void *p, const unsigned *vr, size_t n, int *x, size_t nx) {
    C *c = p;
    (void)nx;
    for (size_t i = 0; i < n; ++i) {
        if (vr[i] == 1) {
            if (!c->tick_on) return fail(c, "n read while `tick` is not active");
            x[i] = c->n;
        } else if (vr[i] == 4) {
            if (!c->big_on) return fail(c, "m read while `big` is not active");
            x[i] = c->m;
        } else if (vr[i] == 5) {
            if (!c->vary_on) return fail(c, "v read while `vary` is not active");
            x[i] = c->v;
        } else return 3;
    }
    return 0;
}
EXPORT int fmi3SetInt32(void *p, const unsigned *vr, size_t n, const int *x, size_t nx) { (void)p; (void)vr; (void)x; (void)nx; return n ? 3 : 0; }
EXPORT int fmi3SetBoolean(void *p, const unsigned *vr, size_t n, const bool *x, size_t nx) { (void)p; (void)vr; (void)x; (void)nx; return n ? 3 : 0; }
EXPORT int fmi3GetBoolean(void *p, const unsigned *vr, size_t n, bool *x, size_t nx) { (void)p; (void)vr; (void)x; (void)nx; return n ? 3 : 0; }
