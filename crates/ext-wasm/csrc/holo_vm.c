// The interpreter side of a converted extension: loads the module into wasm3, links its imports
// and runs its `_start`, which serves the app's commands until there are no more.
//
// Imports from "holo" ask the app (functions named holo_rs_*, written in Rust). The few WASI
// imports the converted code makes are answered here with no files at all: no folders are opened
// to it, standard output and errors go to the app's log, the clock is the system's.

#include "wasm3.h"
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#endif

int32_t holo_rs_http(void* user, const uint8_t* req, uint32_t len);
int32_t holo_rs_js_eval(void* user, const uint8_t* req, uint32_t len);
int32_t holo_rs_img(void* user, const uint8_t* req, uint32_t len);
int32_t holo_rs_take(void* user, uint8_t* dst, uint32_t len);
int32_t holo_rs_pref_get(void* user, const uint8_t* key, uint32_t len);
void holo_rs_pref_set(void* user, const uint8_t* key, uint32_t klen, const uint8_t* value, int32_t vlen);
void holo_rs_log(void* user, const uint8_t* msg, uint32_t len);
int64_t holo_rs_now_ms(void* user);
void holo_rs_sleep_ms(void* user, int32_t ms);
int32_t holo_rs_next_cmd(void* user);
void holo_rs_result(void* user, const uint8_t* data, uint32_t len);
// Fills buf with the system's secure random bytes; 0 when it did.
int32_t holo_rs_random(uint8_t* buf, uint32_t len);

// What the runtime's user data points to: the app's own pointer, and the work one command may do.
typedef struct {
    void* rust;
    // Gas units one command may use (0: no limit); the budget is made whole again as each command begins.
    uint64_t gas_per_cmd;
    // The most gas any one command has used so far.
    uint64_t gas_peak;
} holo_user;

#define USER (((holo_user*) m3_GetUserData(runtime))->rust)

m3ApiRawFunction(h_http) {
    m3ApiReturnType(int32_t);
    m3ApiGetArgMem(uint8_t*, req);
    m3ApiGetArg(int32_t, len);
    if (len < 0) m3ApiTrap(m3Err_trapOutOfBoundsMemoryAccess);
    m3ApiCheckMem(req, len);
    m3ApiReturn(holo_rs_http(USER, req, (uint32_t) len));
}

m3ApiRawFunction(h_js_eval) {
    m3ApiReturnType(int32_t);
    m3ApiGetArgMem(uint8_t*, req);
    m3ApiGetArg(int32_t, len);
    if (len < 0) m3ApiTrap(m3Err_trapOutOfBoundsMemoryAccess);
    m3ApiCheckMem(req, len);
    m3ApiReturn(holo_rs_js_eval(USER, req, (uint32_t) len));
}

m3ApiRawFunction(h_img) {
    m3ApiReturnType(int32_t);
    m3ApiGetArgMem(uint8_t*, req);
    m3ApiGetArg(int32_t, len);
    if (len < 0) m3ApiTrap(m3Err_trapOutOfBoundsMemoryAccess);
    m3ApiCheckMem(req, len);
    m3ApiReturn(holo_rs_img(USER, req, (uint32_t) len));
}

m3ApiRawFunction(h_take) {
    m3ApiGetArgMem(uint8_t*, dst);
    m3ApiGetArg(int32_t, len);
    if (len < 0) m3ApiTrap(m3Err_trapOutOfBoundsMemoryAccess);
    m3ApiCheckMem(dst, len);
    if (holo_rs_take(USER, dst, (uint32_t) len) != 0) m3ApiTrap(m3Err_trapOutOfBoundsMemoryAccess);
    m3ApiSuccess();
}

m3ApiRawFunction(h_pref_get) {
    m3ApiReturnType(int32_t);
    m3ApiGetArgMem(uint8_t*, key);
    m3ApiGetArg(int32_t, len);
    if (len < 0) m3ApiTrap(m3Err_trapOutOfBoundsMemoryAccess);
    m3ApiCheckMem(key, len);
    m3ApiReturn(holo_rs_pref_get(USER, key, (uint32_t) len));
}

m3ApiRawFunction(h_pref_set) {
    m3ApiGetArgMem(uint8_t*, key);
    m3ApiGetArg(int32_t, klen);
    m3ApiGetArgMem(uint8_t*, value);
    m3ApiGetArg(int32_t, vlen);
    if (klen < 0) m3ApiTrap(m3Err_trapOutOfBoundsMemoryAccess);
    m3ApiCheckMem(key, klen);
    if (vlen >= 0) m3ApiCheckMem(value, vlen);
    holo_rs_pref_set(USER, key, (uint32_t) klen, vlen >= 0 ? value : NULL, vlen);
    m3ApiSuccess();
}

m3ApiRawFunction(h_log) {
    m3ApiGetArgMem(uint8_t*, msg);
    m3ApiGetArg(int32_t, len);
    if (len < 0) m3ApiTrap(m3Err_trapOutOfBoundsMemoryAccess);
    m3ApiCheckMem(msg, len);
    holo_rs_log(USER, msg, (uint32_t) len);
    m3ApiSuccess();
}

m3ApiRawFunction(h_now_ms) {
    m3ApiReturnType(int64_t);
    m3ApiReturn(holo_rs_now_ms(USER));
}

m3ApiRawFunction(h_sleep_ms) {
    m3ApiGetArg(int32_t, ms);
    holo_rs_sleep_ms(USER, ms);
    m3ApiSuccess();
}

m3ApiRawFunction(h_next_cmd) {
    m3ApiReturnType(int32_t);
    holo_user* u = (holo_user*) m3_GetUserData(runtime);
    // What the command that just ended used, then a whole budget for the next one.
    if (u->gas_per_cmd) {
        uint64_t used = m3_GetResourceUsage(runtime, c_m3Limit_GasUnits);
        if (used > u->gas_peak) u->gas_peak = used;
    }
    int32_t n = holo_rs_next_cmd(u->rust);
    if (u->gas_per_cmd) {
        m3_SetResourceLimit(runtime, c_m3Limit_GasUnits, u->gas_per_cmd);
    }
    m3ApiReturn(n);
}

m3ApiRawFunction(h_result) {
    m3ApiGetArgMem(uint8_t*, data);
    m3ApiGetArg(int32_t, len);
    if (len < 0) m3ApiTrap(m3Err_trapOutOfBoundsMemoryAccess);
    m3ApiCheckMem(data, len);
    holo_rs_result(USER, data, (uint32_t) len);
    m3ApiSuccess();
}

// ---- WASI, without files ----------------------------------------------------------------------
enum { W_OK = 0, W_BADF = 8, W_SPIPE = 70 };

static int std_fd(int32_t fd) { return fd >= 0 && fd <= 2; }

m3ApiRawFunction(w_sizes_get) {
    m3ApiReturnType(int32_t);
    m3ApiGetArgMem(uint32_t*, count);
    m3ApiGetArgMem(uint32_t*, size);
    m3ApiCheckMem(count, 4);
    m3ApiCheckMem(size, 4);
    *count = 0;
    *size = 0;
    m3ApiReturn(W_OK);
}

m3ApiRawFunction(w_list_get) {
    m3ApiReturnType(int32_t);
    m3ApiGetArg(int32_t, list);
    m3ApiGetArg(int32_t, buf);
    m3ApiReturn(W_OK);
}

m3ApiRawFunction(w_clock_time_get) {
    m3ApiReturnType(int32_t);
    m3ApiGetArg(int32_t, id);
    m3ApiGetArg(int64_t, precision);
    m3ApiGetArgMem(uint8_t*, out);
    m3ApiCheckMem(out, 8);
    uint64_t ns = 0;
#ifdef _WIN32
    if (id == 0) {
        FILETIME ft;
        GetSystemTimeAsFileTime(&ft);
        uint64_t t = ((uint64_t) ft.dwHighDateTime << 32) | (uint64_t) ft.dwLowDateTime;
        const uint64_t EPOCH_DIFF = 116444736000000000ULL;
        ns = (t > EPOCH_DIFF ? t - EPOCH_DIFF : 0) * 100ULL;
    } else {
        LARGE_INTEGER freq, ctr;
        QueryPerformanceFrequency(&freq);
        QueryPerformanceCounter(&ctr);
        if (freq.QuadPart > 0) {
            uint64_t q = (uint64_t) ctr.QuadPart;
            uint64_t f = (uint64_t) freq.QuadPart;
            ns = (q / f) * 1000000000ULL + ((q % f) * 1000000000ULL) / f;
        }
    }
#else
    struct timespec ts;
    clock_gettime(id == 0 ? CLOCK_REALTIME : CLOCK_MONOTONIC, &ts);
    ns = (uint64_t) ts.tv_sec * 1000000000ull + (uint64_t) ts.tv_nsec;
#endif
    memcpy(out, &ns, 8);
    m3ApiReturn(W_OK);
}

m3ApiRawFunction(w_fd_close) {
    m3ApiReturnType(int32_t);
    m3ApiGetArg(int32_t, fd);
    m3ApiReturn(std_fd(fd) ? W_OK : W_BADF);
}

m3ApiRawFunction(w_fd_fdstat_get) {
    m3ApiReturnType(int32_t);
    m3ApiGetArg(int32_t, fd);
    m3ApiGetArgMem(uint8_t*, out);
    if (!std_fd(fd)) m3ApiReturn(W_BADF);
    m3ApiCheckMem(out, 24);
    memset(out, 0, 24);
    out[0] = 2;  // a character device
    uint64_t rights = fd == 0 ? 2 /* read */ : 64 /* write */;
    memcpy(out + 8, &rights, 8);
    m3ApiReturn(W_OK);
}

m3ApiRawFunction(w_fd_fdstat_set_flags) {
    m3ApiReturnType(int32_t);
    m3ApiGetArg(int32_t, fd);
    m3ApiGetArg(int32_t, flags);
    m3ApiReturn(std_fd(fd) ? W_OK : W_BADF);
}

// No folders are opened to the module: the list of them ends at once.
m3ApiRawFunction(w_fd_prestat_get) {
    m3ApiReturnType(int32_t);
    m3ApiGetArg(int32_t, fd);
    m3ApiGetArg(int32_t, out);
    m3ApiReturn(W_BADF);
}

m3ApiRawFunction(w_fd_prestat_dir_name) {
    m3ApiReturnType(int32_t);
    m3ApiGetArg(int32_t, fd);
    m3ApiGetArg(int32_t, path);
    m3ApiGetArg(int32_t, len);
    m3ApiReturn(W_BADF);
}

m3ApiRawFunction(w_fd_read) {
    m3ApiReturnType(int32_t);
    m3ApiGetArg(int32_t, fd);
    m3ApiGetArg(int32_t, iovs);
    m3ApiGetArg(int32_t, count);
    m3ApiGetArgMem(uint32_t*, nread);
    if (!std_fd(fd)) m3ApiReturn(W_BADF);
    m3ApiCheckMem(nread, 4);
    *nread = 0;  // standard input is empty
    m3ApiReturn(W_OK);
}

m3ApiRawFunction(w_fd_seek) {
    m3ApiReturnType(int32_t);
    m3ApiGetArg(int32_t, fd);
    m3ApiGetArg(int64_t, offset);
    m3ApiGetArg(int32_t, whence);
    m3ApiGetArg(int32_t, out);
    m3ApiReturn(std_fd(fd) ? W_SPIPE : W_BADF);
}

m3ApiRawFunction(w_fd_write) {
    m3ApiReturnType(int32_t);
    m3ApiGetArg(int32_t, fd);
    m3ApiGetArgMem(uint32_t*, iovs);
    m3ApiGetArg(int32_t, count);
    m3ApiGetArgMem(uint32_t*, nwritten);
    if (fd != 1 && fd != 2) m3ApiReturn(W_BADF);
    if (count < 0 || count > 1024) m3ApiReturn(28 /* invalid */);
    m3ApiCheckMem(iovs, (uint64_t) count * 8);
    m3ApiCheckMem(nwritten, 4);
    uint32_t total = 0;
    for (int32_t i = 0; i < count; i++) {
        uint32_t off, len;
        memcpy(&off, (uint8_t*) iovs + i * 8, 4);
        memcpy(&len, (uint8_t*) iovs + i * 8 + 4, 4);
        uint8_t* p = m3ApiOffsetToPtr(off);
        m3ApiCheckMem(p, len);
        if (len) holo_rs_log(USER, p, len);
        total += len;
    }
    *nwritten = total;
    m3ApiReturn(W_OK);
}

m3ApiRawFunction(w_path_filestat_get) {
    m3ApiReturnType(int32_t);
    m3ApiGetArg(int32_t, fd);
    m3ApiGetArg(int32_t, flags);
    m3ApiGetArg(int32_t, path);
    m3ApiGetArg(int32_t, len);
    m3ApiGetArg(int32_t, out);
    m3ApiReturn(W_BADF);
}

m3ApiRawFunction(w_path_open) {
    m3ApiReturnType(int32_t);
    m3ApiGetArg(int32_t, fd);
    m3ApiGetArg(int32_t, dirflags);
    m3ApiGetArg(int32_t, path);
    m3ApiGetArg(int32_t, len);
    m3ApiGetArg(int32_t, oflags);
    m3ApiGetArg(int64_t, base);
    m3ApiGetArg(int64_t, inheriting);
    m3ApiGetArg(int32_t, fdflags);
    m3ApiGetArg(int32_t, out);
    m3ApiReturn(W_BADF);
}

m3ApiRawFunction(w_random_get) {
    m3ApiReturnType(int32_t);
    m3ApiGetArgMem(uint8_t*, buf);
    m3ApiGetArg(int32_t, len);
    if (len < 0) m3ApiReturn(28);
    m3ApiCheckMem(buf, len);
    // The system's secure random bytes: a module may make keys or tokens with them.
    if (len > 0 && holo_rs_random(buf, (uint32_t) len) != 0) m3ApiReturn(29);
    m3ApiReturn(W_OK);
}

m3ApiRawFunction(w_proc_exit) {
    m3ApiGetArg(int32_t, code);
    m3ApiTrap(code == 0 ? m3Err_trapExit : m3Err_trapAbort);
}

// ---- running -----------------------------------------------------------------------------------
typedef struct {
    IM3Environment env;
    IM3Runtime rt;
    holo_user user;
} holo_vm;

static void copy_err(char* out, size_t n, const char* a, const char* b) {
    if (n) snprintf(out, n, "%s%s%s", a ? a : "", (a && b && *b) ? ": " : "", b ? b : "");
}

typedef struct { const char* module; const char* name; const char* sig; M3RawCall fn; int required; } link_t;

static const link_t LINKS[] = {
    { "holo", "http", "i(ii)", h_http, 1 },
    { "holo", "take", "v(ii)", h_take, 1 },
    { "holo", "js_eval", "i(ii)", h_js_eval, 0 },
    { "holo", "img", "i(ii)", h_img, 0 },
    { "holo", "pref_get", "i(ii)", h_pref_get, 0 },
    { "holo", "pref_set", "v(iiii)", h_pref_set, 0 },
    { "holo", "log", "v(ii)", h_log, 0 },
    { "holo", "now_ms", "I()", h_now_ms, 0 },
    { "holo", "sleep_ms", "v(i)", h_sleep_ms, 0 },
    { "holo", "next_cmd", "i()", h_next_cmd, 1 },
    { "holo", "result", "v(ii)", h_result, 1 },
    { "wasi_snapshot_preview1", "args_sizes_get", "i(**)", w_sizes_get, 0 },
    { "wasi_snapshot_preview1", "args_get", "i(ii)", w_list_get, 0 },
    { "wasi_snapshot_preview1", "environ_sizes_get", "i(**)", w_sizes_get, 0 },
    { "wasi_snapshot_preview1", "environ_get", "i(ii)", w_list_get, 0 },
    { "wasi_snapshot_preview1", "clock_time_get", "i(iI*)", w_clock_time_get, 0 },
    { "wasi_snapshot_preview1", "fd_close", "i(i)", w_fd_close, 0 },
    { "wasi_snapshot_preview1", "fd_fdstat_get", "i(i*)", w_fd_fdstat_get, 0 },
    { "wasi_snapshot_preview1", "fd_fdstat_set_flags", "i(ii)", w_fd_fdstat_set_flags, 0 },
    { "wasi_snapshot_preview1", "fd_prestat_get", "i(ii)", w_fd_prestat_get, 0 },
    { "wasi_snapshot_preview1", "fd_prestat_dir_name", "i(iii)", w_fd_prestat_dir_name, 0 },
    { "wasi_snapshot_preview1", "fd_read", "i(iii*)", w_fd_read, 0 },
    { "wasi_snapshot_preview1", "fd_seek", "i(iIii)", w_fd_seek, 0 },
    { "wasi_snapshot_preview1", "fd_write", "i(i*i*)", w_fd_write, 0 },
    { "wasi_snapshot_preview1", "path_filestat_get", "i(iiiii)", w_path_filestat_get, 0 },
    { "wasi_snapshot_preview1", "path_open", "i(iiiiiIIii)", w_path_open, 0 },
    { "wasi_snapshot_preview1", "random_get", "i(*i)", w_random_get, 0 },
    { "wasi_snapshot_preview1", "proc_exit", "v(i)", w_proc_exit, 0 },
};

// Loads [bytes] (kept by the caller until holo_vm_free) with [stack] bytes of interpreter stack
// and at most [memory_limit] bytes of module memory (0: no limit). A command may use at most
// [gas_per_cmd] gas units of work (0: no limit): a module that goes on past that traps. Returns
// NULL, or a reason.
holo_vm* holo_vm_new(const uint8_t* bytes, uint32_t len, uint32_t stack, uint64_t memory_limit, uint64_t gas_per_cmd, void* user, char* err, size_t errlen) {
    holo_vm* vm = calloc(1, sizeof *vm);
    if (!vm) { copy_err(err, errlen, "out of memory", NULL); return NULL; }
    vm->user.rust = user;
    vm->user.gas_per_cmd = gas_per_cmd;
    vm->env = m3_NewEnvironment();
    vm->rt = vm->env ? m3_NewRuntime(vm->env, stack, &vm->user) : NULL;
    if (!vm->rt) { copy_err(err, errlen, "out of memory", NULL); goto fail; }
    M3Result r;
    // Armed before anything is compiled: only code compiled after this counts its work.
    if (gas_per_cmd && (r = m3_SetResourceLimit(vm->rt, c_m3Limit_GasUnits, gas_per_cmd))) { copy_err(err, errlen, "work limit", r); goto fail; }
    if (memory_limit && (r = m3_SetResourceLimit(vm->rt, c_m3Limit_MemoryBytes, memory_limit))) { copy_err(err, errlen, "memory limit", r); goto fail; }
    IM3Module mod = NULL;
    if ((r = m3_ParseModule(vm->env, &mod, bytes, len))) { copy_err(err, errlen, "not a module this app can run", r); goto fail; }
    // From here the runtime owns the module, loaded or not.
    if ((r = m3_LoadModule(vm->rt, mod))) {
        copy_err(err, errlen, "the module didn't load", r);
        goto fail;
    }
    for (size_t i = 0; i < sizeof LINKS / sizeof LINKS[0]; i++) {
        r = m3_LinkRawFunction(mod, LINKS[i].module, LINKS[i].name, LINKS[i].sig, LINKS[i].fn);
        if (r && (LINKS[i].required || r != m3Err_functionLookupFailed)) { copy_err(err, errlen, LINKS[i].name, r); goto fail; }
    }
    return vm;
fail:
    if (vm->rt) m3_FreeRuntime(vm->rt);
    if (vm->env) m3_FreeEnvironment(vm->env);
    free(vm);
    return NULL;
}

// Runs the module's `_start` until it returns. 0: it ended by itself; 1: it stopped on a trap
// or an error ([err] says which); [memory_out] gets the module memory in use at the end.
int holo_vm_run(holo_vm* vm, char* err, size_t errlen, uint64_t* memory_out, uint64_t* gas_peak_out) {
    IM3Function start;
    M3Result r = m3_FindFunction(&start, vm->rt, "_start");
    if (!r) r = m3_CallV(start);
    if (memory_out) *memory_out = m3_GetResourceUsage(vm->rt, c_m3Limit_MemoryBytes);
    if (gas_peak_out) {
        uint64_t last = m3_GetResourceUsage(vm->rt, c_m3Limit_GasUnits);
        *gas_peak_out = last > vm->user.gas_peak ? last : vm->user.gas_peak;
    }
    if (!r || r == m3Err_trapExit) return 0;
    M3ErrorInfo info;
    m3_GetErrorInfo(vm->rt, &info);
    copy_err(err, errlen, r, info.message && strcmp(info.message, r) ? info.message : NULL);
    return 1;
}

void holo_vm_free(holo_vm* vm) {
    if (!vm) return;
    m3_FreeRuntime(vm->rt);
    m3_FreeEnvironment(vm->env);
    free(vm);
}
