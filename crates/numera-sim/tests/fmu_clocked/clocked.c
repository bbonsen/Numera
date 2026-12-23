/* A small FMI 3.0 Co-Simulation FMU with clocks, written for the tests of the FMU block.
 *
 *   vr 10 tick  input clock, constant interval 0.3 s, shift 0.1 s
 *   vr 11 big   output clock, ticks with every third tick of `tick`
 *   vr 0  u     Float64 input,  clocked by tick
 *   vr 1  n     Int32   output, clocked by tick: the ticks so far
 *   vr 2  s     Float64 output, clocked by tick: u at the last tick
 *   vr 3  x     Float64 output: the time (not clocked)
 *   vr 4  m     Int32   output, clocked by big: the ticks of big so far
 *
 * It follows the importer strictly: fmi3SetClock only in event mode, a clocked variable set or
 * read only while its clock is active, no step past a tick of `tick` and no tick missed, and
 * fmi3DoStep only in step mode. Anything else is an error. */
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
    int n, m, k, in_event, tick_on, big_on, big_unread;
    void *env;
    Log3 log;
} C;

static int fail(C *c, const char *msg) {
    if (c->log) c->log(c->env, 3, "logStatusError", msg);
    return 3;
}
static double next_tick(C *c) { return c->t0 + 0.1 + 0.3 * c->k; }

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
    if (c->t >= next_tick(c) - 1e-9) return fail(c, "a tick of `tick` was missed");
    c->in_event = 0;
    return 0;
}
EXPORT int fmi3SetClock(void *p, const unsigned *vr, size_t n, const bool *on) {
    C *c = p;
    if (!c->in_event) return fail(c, "fmi3SetClock outside event mode");
    for (size_t i = 0; i < n; ++i) {
        if (vr[i] != 10) return fail(c, "fmi3SetClock of a clock that is not an input clock");
        if (!on[i]) continue;
        if (c->t < next_tick(c) - 1e-9 || c->t > next_tick(c) + 1e-9) return fail(c, "`tick` set at the wrong time");
        c->tick_on = 1;
        c->k += 1;
        c->n += 1;
        if (c->n % 3 == 0) { c->big_on = 1; c->big_unread = 1; c->m += 1; }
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
    *need = false; *term = false; *nom = false; *val = c->tick_on; *def = false; *next = 0.0;
    c->tick_on = 0;
    c->big_on = 0;
    return 0;
}
EXPORT int fmi3DoStep(void *p, double t, double h, bool nosave, bool *ev, bool *term, bool *early, double *last) {
    C *c = p;
    (void)nosave;
    *ev = false; *term = false; *early = false;
    if (c->in_event) return fail(c, "fmi3DoStep in event mode");
    if (t + h > next_tick(c) + 1e-9) return fail(c, "fmi3DoStep past a tick of `tick`");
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
        } else return 3;
    }
    return 0;
}
EXPORT int fmi3SetInt32(void *p, const unsigned *vr, size_t n, const int *x, size_t nx) { (void)p; (void)vr; (void)x; (void)nx; return n ? 3 : 0; }
EXPORT int fmi3SetBoolean(void *p, const unsigned *vr, size_t n, const bool *x, size_t nx) { (void)p; (void)vr; (void)x; (void)nx; return n ? 3 : 0; }
EXPORT int fmi3GetBoolean(void *p, const unsigned *vr, size_t n, bool *x, size_t nx) { (void)p; (void)vr; (void)x; (void)nx; return n ? 3 : 0; }
