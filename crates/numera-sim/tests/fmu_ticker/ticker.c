/* A small FMI 3.0 Co-Simulation FMU with event mode, written for the tests of the FMU block.
 *
 *   vr 0 u      Float64 input
 *   vr 1 n      Int32   output: time events so far (one every `period`)
 *   vr 2 s      Float64 output: u sampled at the last time event
 *   vr 3 period Float64 parameter (0.25)
 *   vr 4 x      Float64 output: grows at 1/s, back to 0 at a state event when it reaches 0.6
 *   vr 5 r      Int32   output: state events so far
 *
 * Time events are reported by fmi3UpdateDiscreteStates (nextEventTime); a step that would pass
 * one is an error, so the importer must stop there. A state event is reported at the end of the
 * step that reaches it (eventHandlingNeeded). fmi3DoStep only works in step mode and
 * fmi3UpdateDiscreteStates only in event mode: calls in the wrong mode are errors. */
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
    double t, u, s, period, x, next;
    int n, r, event_mode, in_event;
    void *env;
    Log3 log;
} T;

static int fail(T *m, const char *msg) {
    if (m->log) m->log(m->env, 3, "logStatusError", msg);
    return 3;
}

EXPORT const char *fmi3GetVersion(void) { return "3.0"; }
EXPORT void *fmi3InstantiateCoSimulation(const char *name, const char *token, const char *res, bool vis, bool log, bool ev, bool early,
                                         const unsigned *req, size_t nreq, void *env, Log3 lm, void *ic) {
    (void)name; (void)token; (void)res; (void)vis; (void)log; (void)early; (void)req; (void)nreq; (void)ic;
    T *m = calloc(1, sizeof(T));
    if (!m) return NULL;
    m->period = 0.25;
    m->event_mode = ev;
    m->env = env;
    m->log = lm;
    return m;
}
EXPORT void fmi3FreeInstance(void *c) { free(c); }
EXPORT int fmi3EnterInitializationMode(void *c, bool a, double tol, double t0, bool s, double stop) {
    (void)a; (void)tol; (void)s; (void)stop;
    ((T *)c)->t = t0;
    return 0;
}
EXPORT int fmi3ExitInitializationMode(void *c) {
    T *m = c;
    m->next = m->t + m->period;
    m->s = m->u;
    /* with event mode the FMU is now in event mode, else in step mode */
    m->in_event = m->event_mode;
    return 0;
}
EXPORT int fmi3Terminate(void *c) { (void)c; return 0; }
EXPORT int fmi3Reset(void *c) { (void)c; return 3; }
EXPORT int fmi3EnterEventMode(void *c) {
    T *m = c;
    if (!m->event_mode) return fail(m, "fmi3EnterEventMode without event mode");
    m->in_event = 1;
    return 0;
}
EXPORT int fmi3EnterStepMode(void *c) {
    T *m = c;
    if (!m->in_event) return fail(m, "fmi3EnterStepMode outside event mode");
    m->in_event = 0;
    return 0;
}
EXPORT int fmi3UpdateDiscreteStates(void *c, bool *need, bool *term, bool *nom, bool *val, bool *def, double *next) {
    T *m = c;
    if (!m->in_event) return fail(m, "fmi3UpdateDiscreteStates outside event mode");
    *need = false; *term = false; *nom = false; *val = false;
    if (m->t >= m->next - 1e-12) {
        m->n += 1;
        m->s = m->u;
        while (m->next <= m->t + 1e-12) m->next += m->period;
        *val = true;
    }
    if (m->x >= 0.6 - 1e-12) {
        m->x = 0.0;
        m->r += 1;
        *val = true;
    }
    *def = true;
    *next = m->next;
    return 0;
}
EXPORT int fmi3DoStep(void *c, double t, double h, bool nosave, bool *ev, bool *term, bool *early, double *last) {
    T *m = c;
    (void)nosave;
    *ev = false; *term = false; *early = false;
    if (m->in_event) return fail(m, "fmi3DoStep in event mode");
    if (m->event_mode && t + h > m->next + 1e-9) return fail(m, "fmi3DoStep past a time event");
    if (!m->event_mode) {
        /* no event mode: the events happen inside the step, at its end */
        m->x += h;
        m->t = t + h;
        if (m->t >= m->next - 1e-12) { m->n += 1; m->s = m->u; while (m->next <= m->t + 1e-12) m->next += m->period; }
        if (m->x >= 0.6 - 1e-12) { m->x = 0.0; m->r += 1; }
        *last = m->t;
        return 0;
    }
    m->x += h;
    m->t = t + h;
    *last = m->t;
    *ev = m->x >= 0.6 - 1e-12;
    return 0;
}
EXPORT int fmi3SetFloat64(void *c, const unsigned *vr, size_t n, const double *x, size_t nx) {
    T *m = c;
    (void)nx;
    for (size_t i = 0; i < n; ++i) {
        if (vr[i] == 0) m->u = x[i];
        else if (vr[i] == 3) m->period = x[i];
        else return 3;
    }
    return 0;
}
EXPORT int fmi3GetFloat64(void *c, const unsigned *vr, size_t n, double *x, size_t nx) {
    T *m = c;
    (void)nx;
    for (size_t i = 0; i < n; ++i) {
        switch (vr[i]) {
        case 0: x[i] = m->u; break;
        case 2: x[i] = m->s; break;
        case 3: x[i] = m->period; break;
        case 4: x[i] = m->x; break;
        default: return 3;
        }
    }
    return 0;
}
EXPORT int fmi3SetInt32(void *c, const unsigned *vr, size_t n, const int *x, size_t nx) { (void)c; (void)vr; (void)x; (void)nx; return n ? 3 : 0; }
EXPORT int fmi3GetInt32(void *c, const unsigned *vr, size_t n, int *x, size_t nx) {
    T *m = c;
    (void)nx;
    for (size_t i = 0; i < n; ++i) {
        if (vr[i] == 1) x[i] = m->n;
        else if (vr[i] == 5) x[i] = m->r;
        else return 3;
    }
    return 0;
}
EXPORT int fmi3SetBoolean(void *c, const unsigned *vr, size_t n, const bool *x, size_t nx) { (void)c; (void)vr; (void)x; (void)nx; return n ? 3 : 0; }
EXPORT int fmi3GetBoolean(void *c, const unsigned *vr, size_t n, bool *x, size_t nx) { (void)c; (void)vr; (void)x; (void)nx; return n ? 3 : 0; }
