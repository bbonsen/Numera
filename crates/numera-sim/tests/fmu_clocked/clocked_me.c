/* A small FMI 3.0 Model Exchange FMU with clocks, written for the tests of the FMU block.
 *
 *   vr 20 x      Float64 continuous state, der(x) = 1 (vr 21)
 *   vr 10 tick   input clock, constant interval 0.25 s
 *   vr 11 later  input clock, countdown: each odd tick of `tick` sets it 0.1 s ahead
 *   vr 0  u      Float64 input,  clocked by tick
 *   vr 1  n      Int32   output, clocked by tick: the ticks so far
 *   vr 2  s      Float64 output, clocked by tick: u at the last tick
 *   vr 3  y      Float64 output: x (not clocked)
 *   vr 4  l      Float64 output, clocked by later: the time of its last tick
 *
 * It follows the importer strictly: clocks set only in event mode and exactly at their times,
 * clocked variables set or read only while their clock is active, no integrator step completed
 * past a tick, no continuous time left at a tick without it, and the interval of `later` asked
 * in event mode before continuous time once set. Anything else is an error. */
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
    double t, t0, x, u, s, l, later_at;
    int n, k, in_event, tick_on, later_set, later_told, later_on;
    void *env;
    Log3 log;
} C;

static int fail(C *c, const char *msg) {
    if (c->log) c->log(c->env, 3, "logStatusError", msg);
    return 3;
}
static double next_tick(C *c) {
    double a = c->t0 + 0.25 * c->k;
    return c->later_set && c->later_told && c->later_at < a ? c->later_at : a;
}

EXPORT const char *fmi3GetVersion(void) { return "3.0"; }
EXPORT void *fmi3InstantiateModelExchange(const char *name, const char *token, const char *res, bool vis, bool log, void *env, Log3 lm) {
    (void)name; (void)token; (void)res; (void)vis; (void)log;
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
    return 0;
}
EXPORT int fmi3ExitInitializationMode(void *p) { ((C *)p)->in_event = 1; return 0; }
EXPORT int fmi3Terminate(void *p) { (void)p; return 0; }
EXPORT int fmi3EnterEventMode(void *p) {
    C *c = p;
    if (c->t > next_tick(c) + 1e-9) return fail(c, "event mode after a tick was missed");
    c->in_event = 1;
    return 0;
}
EXPORT int fmi3EnterContinuousTimeMode(void *p) {
    C *c = p;
    if (!c->in_event) return fail(c, "fmi3EnterContinuousTimeMode outside event mode");
    if (c->t >= next_tick(c) - 1e-9) return fail(c, "continuous time at a tick that was not set");
    if (c->later_set && !c->later_told) return fail(c, "continuous time before the interval of `later` was asked");
    c->in_event = 0;
    return 0;
}
EXPORT int fmi3SetTime(void *p, double t) { ((C *)p)->t = t; return 0; }
EXPORT int fmi3SetContinuousStates(void *p, const double *x, size_t n) {
    C *c = p;
    if (n != 1) return fail(c, "one state");
    c->x = x[0];
    return 0;
}
EXPORT int fmi3GetContinuousStates(void *p, double *x, size_t n) {
    C *c = p;
    if (n != 1) return fail(c, "one state");
    x[0] = c->x;
    return 0;
}
EXPORT int fmi3GetContinuousStateDerivatives(void *p, double *dx, size_t n) {
    C *c = p;
    if (n != 1) return fail(c, "one state");
    dx[0] = 1.0;
    return 0;
}
EXPORT int fmi3GetEventIndicators(void *p, double *g, size_t n) { (void)p; (void)g; return n ? 3 : 0; }
EXPORT int fmi3CompletedIntegratorStep(void *p, bool nosave, bool *enter, bool *term) {
    C *c = p;
    (void)nosave;
    *enter = false; *term = false;
    if (c->t > next_tick(c) + 1e-9) return fail(c, "an integrator step completed past a tick");
    return 0;
}
EXPORT int fmi3SetClock(void *p, const unsigned *vr, size_t n, const bool *on) {
    C *c = p;
    if (!c->in_event) return fail(c, "fmi3SetClock outside event mode");
    for (size_t i = 0; i < n; ++i) {
        if (!on[i]) continue;
        if (vr[i] == 11) {
            if (!c->later_set || !c->later_told || c->t < c->later_at - 1e-9 || c->t > c->later_at + 1e-9) return fail(c, "`later` set at the wrong time");
            c->later_set = 0;
            c->later_on = 1;
            c->l = c->t;
            continue;
        }
        if (vr[i] != 10) return fail(c, "fmi3SetClock of a clock that is not an input clock");
        double at = c->t0 + 0.25 * c->k;
        if (c->t < at - 1e-9 || c->t > at + 1e-9) return fail(c, "`tick` set at the wrong time");
        c->tick_on = 1;
        c->k += 1;
        c->n += 1;
        if (c->n % 2 == 1) { c->later_set = 1; c->later_told = 0; c->later_at = c->t + 0.1; }
    }
    return 0;
}
EXPORT int fmi3GetClock(void *p, const unsigned *vr, size_t n, bool *on) { (void)vr; (void)on; return n ? fail(p, "there are no output clocks") : 0; }
EXPORT int fmi3GetIntervalDecimal(void *p, const unsigned *vr, size_t n, double *iv, int *q) {
    C *c = p;
    for (size_t i = 0; i < n; ++i) {
        if (vr[i] != 11) return fail(c, "fmi3GetIntervalDecimal of a clock that is not countdown");
        if (!c->in_event) return fail(c, "the interval of `later` asked outside event mode");
        q[i] = c->later_set && !c->later_told ? 2 : 1;
        iv[i] = 0.1;
        c->later_told = 1;
    }
    return 0;
}
EXPORT int fmi3UpdateDiscreteStates(void *p, bool *need, bool *term, bool *nom, bool *val, bool *def, double *next) {
    C *c = p;
    if (!c->in_event) return fail(c, "fmi3UpdateDiscreteStates outside event mode");
    *need = false; *term = false; *nom = false; *val = false; *def = false; *next = 0.0;
    c->tick_on = 0;
    c->later_on = 0;
    return 0;
}
EXPORT int fmi3SetFloat64(void *p, const unsigned *vr, size_t n, const double *x, size_t nx) {
    C *c = p;
    (void)nx;
    for (size_t i = 0; i < n; ++i) {
        if (vr[i] != 0) return fail(c, "fmi3SetFloat64 of a variable that is not an input");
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
        } else if (vr[i] == 4) {
            if (!c->later_on) return fail(c, "l read while `later` is not active");
            x[i] = c->l;
        } else if (vr[i] == 3 || vr[i] == 20) x[i] = c->x;
        else return fail(c, "fmi3GetFloat64 of an unknown variable");
    }
    return 0;
}
EXPORT int fmi3GetInt32(void *p, const unsigned *vr, size_t n, int *x, size_t nx) {
    C *c = p;
    (void)nx;
    for (size_t i = 0; i < n; ++i) {
        if (vr[i] != 1) return fail(c, "fmi3GetInt32 of an unknown variable");
        if (!c->tick_on) return fail(c, "n read while `tick` is not active");
        x[i] = c->n;
    }
    return 0;
}
EXPORT int fmi3SetInt32(void *p, const unsigned *vr, size_t n, const int *x, size_t nx) { (void)p; (void)vr; (void)x; (void)nx; return n ? 3 : 0; }
EXPORT int fmi3SetBoolean(void *p, const unsigned *vr, size_t n, const bool *x, size_t nx) { (void)p; (void)vr; (void)x; (void)nx; return n ? 3 : 0; }
EXPORT int fmi3GetBoolean(void *p, const unsigned *vr, size_t n, bool *x, size_t nx) { (void)p; (void)vr; (void)x; (void)nx; return n ? 3 : 0; }
