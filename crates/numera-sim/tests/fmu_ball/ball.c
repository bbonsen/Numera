/* A bouncing ball written by hand as an FMU (FMI 2.0, or FMI 3.0 with FMI3 defined), for
 * the tests of the FMU block: Model Exchange with a state event (the bounce) and time
 * events (a tick every `period` seconds), and Integer and Boolean variables.
 *
 * value references:
 *   0 h      Real    output, state        5 e       Real    parameter
 *   1 der(h) Real    local                6 count   Integer output (bounces)
 *   2 v      Real    local, state         7 k       Integer input
 *   3 der(v) Real    local                8 total   Integer output: count + k
 *   4 g      Real    parameter            9 tick    Boolean output, toggles at time events
 *  10 on     Boolean input                11 period Real   parameter
 *  12 hon    Real    output: h when `on`, else 0
 *  13 limit  Integer parameter: the ball stops after this many bounces (0: never)
 *  14 time   Float64 independent (FMI 3)
 *
 * Co-Simulation integrates with a small fixed step and catches bounces and ticks at it. */
#include <stdlib.h>
#include <string.h>
#include <math.h>
#include <stdbool.h>
#ifdef _WIN32
#define EXPORT __declspec(dllexport)
#else
#define EXPORT __attribute__((visibility("default")))
#endif

typedef struct {
    double t, h, v, g, e, period, next_tick;
    int count, k, tick, on, limit, stopped, cs;
} Ball;

static double ball_hon(Ball *b) { return b->on ? b->h : 0.0; }
static double ball_dv(Ball *b) { return b->stopped ? 0.0 : -b->g; }
static double ball_dh(Ball *b) { return b->stopped ? 0.0 : b->v; }

static void ball_reset(Ball *b) {
    memset(b, 0, sizeof *b);
    b->h = 1.0; b->g = 9.81; b->e = 0.8; b->period = 0.25; b->on = 1;
}

/* the event: a bounce when the ball is at the floor going down, a tick at its time */
static int ball_event(Ball *b) {
    int changed = 0;
    if (!b->stopped && b->h <= 0.0 && b->v < 0.0) {
        b->h = 0.0;
        b->v = -b->e * b->v;
        b->count++;
        if (b->limit > 0 && b->count >= b->limit) { b->stopped = 1; b->v = 0.0; }
        changed = 1;
    }
    if (b->t >= b->next_tick - 1e-12) {
        b->tick = !b->tick;
        while (b->next_tick <= b->t + 1e-12) b->next_tick += b->period;
    }
    return changed;
}

static double *real_of(Ball *b, unsigned vr) {
    switch (vr) {
    case 0: return &b->h; case 2: return &b->v; case 4: return &b->g; case 5: return &b->e;
    case 11: return &b->period; case 14: return &b->t;
    default: return NULL;
    }
}
static int *int_of(Ball *b, unsigned vr) {
    switch (vr) {
    case 6: return &b->count; case 7: return &b->k; case 13: return &b->limit;
    case 9: return &b->tick; case 10: return &b->on;
    default: return NULL;
    }
}
static int get_real(Ball *b, unsigned vr, double *x) {
    double *p = real_of(b, vr);
    if (p) { *x = *p; return 0; }
    switch (vr) {
    case 1: *x = ball_dh(b); return 0;
    case 3: *x = ball_dv(b); return 0;
    case 12: *x = ball_hon(b); return 0;
    default: return 3;
    }
}
static int get_int(Ball *b, unsigned vr, int *x) {
    if (vr == 8) { *x = b->count + b->k; return 0; }
    int *p = int_of(b, vr);
    if (!p) return 3;
    *x = *p;
    return 0;
}
static void cs_step(Ball *b, double h) {
    double dt = 1e-4;
    int n = (int)ceil(h / dt - 1e-9);
    for (int i = 0; i < n; i++) {
        double s = h / n;
        b->v += s * ball_dv(b);
        b->h += s * ball_dh(b);
        b->t += s;
        ball_event(b);
    }
}

#ifndef FMI3
/* ---------------------------------------------------------------- FMI 2.0 */
typedef struct { int new_needed, terminate, nominals, values, next_defined; double next; } EventInfo;
EXPORT const char *fmi2GetTypesPlatform(void) { return "default"; }
EXPORT const char *fmi2GetVersion(void) { return "2.0"; }
EXPORT void *fmi2Instantiate(const char *name, int type, const char *guid, const char *res, const void *cb, int vis, int log) {
    (void)name; (void)res; (void)cb; (void)vis; (void)log;
    if (strcmp(guid, "{ball-2}") != 0) return NULL;
    Ball *b = malloc(sizeof *b);
    ball_reset(b);
    b->cs = type == 1;
    return b;
}
EXPORT void fmi2FreeInstance(void *c) { free(c); }
EXPORT int fmi2SetupExperiment(void *c, int a, double tol, double t0, int s, double stop) { (void)a; (void)tol; (void)s; (void)stop; ((Ball *)c)->t = t0; return 0; }
EXPORT int fmi2EnterInitializationMode(void *c) { (void)c; return 0; }
EXPORT int fmi2ExitInitializationMode(void *c) { Ball *b = c; b->next_tick = b->t + b->period; return 0; }
EXPORT int fmi2Terminate(void *c) { (void)c; return 0; }
EXPORT int fmi2Reset(void *c) { ball_reset(c); return 0; }
EXPORT int fmi2SetReal(void *c, const unsigned *vr, size_t n, const double *x) {
    for (size_t i = 0; i < n; i++) { double *p = real_of(c, vr[i]); if (!p) return 3; *p = x[i]; }
    return 0;
}
EXPORT int fmi2GetReal(void *c, const unsigned *vr, size_t n, double *x) {
    for (size_t i = 0; i < n; i++) if (get_real(c, vr[i], &x[i])) return 3;
    return 0;
}
EXPORT int fmi2SetInteger(void *c, const unsigned *vr, size_t n, const int *x) {
    for (size_t i = 0; i < n; i++) { if (vr[i] != 7 && vr[i] != 13) return 3; *int_of(c, vr[i]) = x[i]; }
    return 0;
}
EXPORT int fmi2GetInteger(void *c, const unsigned *vr, size_t n, int *x) {
    for (size_t i = 0; i < n; i++) if (get_int(c, vr[i], &x[i])) return 3;
    return 0;
}
EXPORT int fmi2SetBoolean(void *c, const unsigned *vr, size_t n, const int *x) {
    for (size_t i = 0; i < n; i++) { if (vr[i] != 10) return 3; ((Ball *)c)->on = x[i] != 0; }
    return 0;
}
EXPORT int fmi2GetBoolean(void *c, const unsigned *vr, size_t n, int *x) {
    for (size_t i = 0; i < n; i++) if (get_int(c, vr[i], &x[i])) return 3;
    return 0;
}
EXPORT int fmi2SetTime(void *c, double t) { ((Ball *)c)->t = t; return 0; }
EXPORT int fmi2SetContinuousStates(void *c, const double *x, size_t n) { Ball *b = c; if (n != 2) return 3; b->h = x[0]; b->v = x[1]; return 0; }
EXPORT int fmi2GetContinuousStates(void *c, double *x, size_t n) { Ball *b = c; if (n != 2) return 3; x[0] = b->h; x[1] = b->v; return 0; }
EXPORT int fmi2GetDerivatives(void *c, double *dx, size_t n) { Ball *b = c; if (n != 2) return 3; dx[0] = ball_dh(b); dx[1] = ball_dv(b); return 0; }
EXPORT int fmi2GetEventIndicators(void *c, double *z, size_t n) { Ball *b = c; if (n != 1) return 3; z[0] = b->stopped ? 1.0 : b->h; return 0; }
EXPORT int fmi2EnterEventMode(void *c) { (void)c; return 0; }
EXPORT int fmi2NewDiscreteStates(void *c, EventInfo *e) {
    Ball *b = c;
    memset(e, 0, sizeof *e);
    e->values = ball_event(b);
    e->next_defined = 1;
    e->next = b->next_tick;
    return 0;
}
EXPORT int fmi2EnterContinuousTimeMode(void *c) { (void)c; return 0; }
EXPORT int fmi2CompletedIntegratorStep(void *c, int nosave, int *enter, int *term) { (void)c; (void)nosave; *enter = 0; *term = 0; return 0; }
EXPORT int fmi2DoStep(void *c, double t, double h, int nosave) { (void)t; (void)nosave; cs_step(c, h); return 0; }
#else
/* ---------------------------------------------------------------- FMI 3.0 */
typedef void (*Log3)(void *, int, const char *, const char *);
static void *inst(const char *token, int cs) {
    if (strcmp(token, "{ball-3}") != 0) return NULL;
    Ball *b = malloc(sizeof *b);
    ball_reset(b);
    b->cs = cs;
    return b;
}
EXPORT const char *fmi3GetVersion(void) { return "3.0"; }
EXPORT void *fmi3InstantiateModelExchange(const char *name, const char *token, const char *res, bool vis, bool log, void *env, Log3 lm) {
    (void)name; (void)res; (void)vis; (void)log; (void)env; (void)lm;
    return inst(token, 0);
}
EXPORT void *fmi3InstantiateCoSimulation(const char *name, const char *token, const char *res, bool vis, bool log, bool ev, bool early, const unsigned *req, size_t nreq, void *env, Log3 lm, void *ic) {
    (void)name; (void)res; (void)vis; (void)log; (void)ev; (void)early; (void)req; (void)nreq; (void)env; (void)lm; (void)ic;
    return inst(token, 1);
}
EXPORT void fmi3FreeInstance(void *c) { free(c); }
EXPORT int fmi3EnterInitializationMode(void *c, bool a, double tol, double t0, bool s, double stop) { (void)a; (void)tol; (void)s; (void)stop; ((Ball *)c)->t = t0; return 0; }
EXPORT int fmi3ExitInitializationMode(void *c) { Ball *b = c; b->next_tick = b->t + b->period; return 0; }
EXPORT int fmi3Terminate(void *c) { (void)c; return 0; }
EXPORT int fmi3SetFloat64(void *c, const unsigned *vr, size_t n, const double *x, size_t nx) {
    (void)nx;
    for (size_t i = 0; i < n; i++) { double *p = real_of(c, vr[i]); if (!p) return 3; *p = x[i]; }
    return 0;
}
EXPORT int fmi3GetFloat64(void *c, const unsigned *vr, size_t n, double *x, size_t nx) {
    (void)nx;
    for (size_t i = 0; i < n; i++) if (get_real(c, vr[i], &x[i])) return 3;
    return 0;
}
EXPORT int fmi3SetInt32(void *c, const unsigned *vr, size_t n, const int *x, size_t nx) {
    (void)nx;
    for (size_t i = 0; i < n; i++) { if (vr[i] != 7 && vr[i] != 13) return 3; *int_of(c, vr[i]) = x[i]; }
    return 0;
}
EXPORT int fmi3GetInt32(void *c, const unsigned *vr, size_t n, int *x, size_t nx) {
    (void)nx;
    for (size_t i = 0; i < n; i++) if (get_int(c, vr[i], &x[i])) return 3;
    return 0;
}
EXPORT int fmi3SetBoolean(void *c, const unsigned *vr, size_t n, const bool *x, size_t nx) {
    (void)nx;
    for (size_t i = 0; i < n; i++) { if (vr[i] != 10) return 3; ((Ball *)c)->on = x[i]; }
    return 0;
}
EXPORT int fmi3GetBoolean(void *c, const unsigned *vr, size_t n, bool *x, size_t nx) {
    (void)nx;
    for (size_t i = 0; i < n; i++) { int v; if (get_int(c, vr[i], &v)) return 3; x[i] = v != 0; }
    return 0;
}
EXPORT int fmi3SetTime(void *c, double t) { ((Ball *)c)->t = t; return 0; }
EXPORT int fmi3SetContinuousStates(void *c, const double *x, size_t n) { Ball *b = c; if (n != 2) return 3; b->h = x[0]; b->v = x[1]; return 0; }
EXPORT int fmi3GetContinuousStates(void *c, double *x, size_t n) { Ball *b = c; if (n != 2) return 3; x[0] = b->h; x[1] = b->v; return 0; }
EXPORT int fmi3GetContinuousStateDerivatives(void *c, double *dx, size_t n) { Ball *b = c; if (n != 2) return 3; dx[0] = ball_dh(b); dx[1] = ball_dv(b); return 0; }
EXPORT int fmi3GetEventIndicators(void *c, double *z, size_t n) { Ball *b = c; if (n != 1) return 3; z[0] = b->stopped ? 1.0 : b->h; return 0; }
EXPORT int fmi3EnterEventMode(void *c) { (void)c; return 0; }
EXPORT int fmi3UpdateDiscreteStates(void *c, bool *need, bool *term, bool *nom, bool *val, bool *def, double *next) {
    Ball *b = c;
    *need = false; *term = false; *nom = false;
    *val = ball_event(b);
    *def = true;
    *next = b->next_tick;
    return 0;
}
EXPORT int fmi3EnterContinuousTimeMode(void *c) { (void)c; return 0; }
EXPORT int fmi3CompletedIntegratorStep(void *c, bool nosave, bool *enter, bool *term) { (void)c; (void)nosave; *enter = false; *term = false; return 0; }
EXPORT int fmi3DoStep(void *c, double t, double h, bool nosave, bool *ev, bool *term, bool *early, double *last) {
    (void)t; (void)nosave;
    cs_step(c, h);
    *ev = false; *term = false; *early = false; *last = ((Ball *)c)->t;
    return 0;
}
#endif
