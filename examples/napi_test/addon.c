#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>
#include <stdio.h>
#include <pthread.h>

typedef struct napi_env__* napi_env;
typedef struct napi_value__* napi_value;
typedef struct napi_callback_info__* napi_callback_info;
typedef struct napi_deferred__* napi_deferred;
typedef struct napi_async_work__* napi_async_work;
typedef struct napi_threadsafe_function__* napi_threadsafe_function;
typedef int napi_status;
typedef int napi_valuetype;
typedef int napi_threadsafe_function_release_mode;
typedef int napi_threadsafe_function_call_mode;

#define NAPI_AUTO_LENGTH ((size_t)-1)

enum {
    napi_ok = 0,
    napi_number = 3,
    napi_string = 4,
    napi_object = 6
};

enum {
    napi_tsfn_release = 0,
    napi_tsfn_abort = 1
};

enum {
    napi_tsfn_nonblocking = 0,
    napi_tsfn_blocking = 1
};

typedef napi_value (*napi_callback)(napi_env env, napi_callback_info info);
typedef void (*napi_finalize)(napi_env env, void* finalize_data, void* finalize_hint);
typedef void (*napi_async_execute_callback)(napi_env env, void* data);
typedef void (*napi_async_complete_callback)(napi_env env, napi_status status, void* data);
typedef void (*napi_threadsafe_function_call_js)(napi_env env, napi_value js_callback, void* context, void* data);

typedef struct {
    const char* utf8name;
    napi_value name;
    napi_callback method;
    napi_callback getter;
    napi_callback setter;
    napi_value value;
    unsigned int attributes;
    void* data;
} napi_property_descriptor;

typedef struct {
    int nm_version;
    unsigned int nm_flags;
    const char* nm_filename;
    napi_value (*nm_register_func)(napi_env env, napi_value exports);
    const char* nm_modname;
    void* nm_priv;
    void* reserved[4];
} napi_module;

extern void napi_module_register(napi_module* mod);
extern napi_status napi_get_cb_info(napi_env env, napi_callback_info cbinfo, size_t* argc, napi_value* argv, napi_value* this_arg, void** data);
extern napi_status napi_typeof(napi_env env, napi_value value, napi_valuetype* result);
extern napi_status napi_get_value_int32(napi_env env, napi_value value, int32_t* result);
extern napi_status napi_get_value_string_utf8(napi_env env, napi_value value, char* buf, size_t bufsize, size_t* result);
extern napi_status napi_create_int32(napi_env env, int32_t value, napi_value* result);
extern napi_status napi_create_string_utf8(napi_env env, const char* str, size_t length, napi_value* result);
extern napi_status napi_create_object(napi_env env, napi_value* result);
extern napi_status napi_set_named_property(napi_env env, napi_value object, const char* utf8name, napi_value value);
extern napi_status napi_get_named_property(napi_env env, napi_value object, const char* utf8name, napi_value* result);
extern napi_status napi_define_properties(napi_env env, napi_value object, size_t property_count, const napi_property_descriptor* properties);
extern napi_status napi_throw_error(napi_env env, const char* code, const char* msg);
extern napi_status napi_throw_type_error(napi_env env, const char* code, const char* msg);
extern napi_status napi_get_undefined(napi_env env, napi_value* result);
extern napi_status napi_call_function(napi_env env, napi_value recv, napi_value func, size_t argc, const napi_value* argv, napi_value* result);
extern napi_status napi_create_buffer_copy(napi_env env, size_t length, const void* data, void** result_data, napi_value* result);
extern napi_status napi_get_buffer_info(napi_env env, napi_value value, void** data, size_t* length);
extern napi_status napi_is_buffer(napi_env env, napi_value value, bool* result);
extern napi_status napi_create_promise(napi_env env, napi_deferred* deferred, napi_value* promise);
extern napi_status napi_resolve_deferred(napi_env env, napi_deferred deferred, napi_value resolution);
extern napi_status napi_create_async_work(napi_env env, napi_value async_resource, napi_value async_resource_name, napi_async_execute_callback execute, napi_async_complete_callback complete, void* data, napi_async_work* result);
extern napi_status napi_delete_async_work(napi_env env, napi_async_work work);
extern napi_status napi_queue_async_work(napi_env env, napi_async_work work);
extern napi_status napi_create_threadsafe_function(napi_env env, napi_value func, napi_value async_resource, napi_value async_resource_name, size_t max_queue_size, size_t initial_thread_count, void* thread_finalize_data, napi_finalize thread_finalize_cb, void* context, napi_threadsafe_function_call_js call_js_cb, napi_threadsafe_function* result);
extern napi_status napi_call_threadsafe_function(napi_threadsafe_function func, void* data, napi_threadsafe_function_call_mode is_blocking);
extern napi_status napi_release_threadsafe_function(napi_threadsafe_function func, napi_threadsafe_function_release_mode mode);
extern napi_status napi_acquire_threadsafe_function(napi_threadsafe_function func);
extern napi_status napi_ref_threadsafe_function(napi_env env, napi_threadsafe_function func);
extern napi_status napi_unref_threadsafe_function(napi_env env, napi_threadsafe_function func);

static napi_value Add(napi_env env, napi_callback_info info) {
    size_t argc = 2;
    napi_value args[2];
    napi_get_cb_info(env, info, &argc, args, NULL, NULL);
    if (argc < 2) {
        napi_throw_type_error(env, "ERR_INVALID_ARG", "Expected 2 arguments");
        return NULL;
    }
    int32_t a = 0, b = 0;
    if (napi_get_value_int32(env, args[0], &a) != napi_ok ||
        napi_get_value_int32(env, args[1], &b) != napi_ok) {
        napi_throw_type_error(env, "ERR_INVALID_ARG", "Arguments must be numbers");
        return NULL;
    }
    napi_value res;
    napi_create_int32(env, a + b, &res);
    return res;
}

static napi_value Greet(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value args[1];
    napi_get_cb_info(env, info, &argc, args, NULL, NULL);
    char name[128] = {0};
    size_t len = 0;
    if (argc < 1 || napi_get_value_string_utf8(env, args[0], name, sizeof(name), &len) != napi_ok) {
        napi_throw_type_error(env, "ERR_INVALID_ARG", "Expected string argument");
        return NULL;
    }
    char out[256];
    snprintf(out, sizeof(out), "Hello, %s!", name);
    napi_value res;
    napi_create_string_utf8(env, out, NAPI_AUTO_LENGTH, &res);
    return res;
}

static napi_value MutateObj(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value args[1];
    napi_get_cb_info(env, info, &argc, args, NULL, NULL);
    if (argc < 1) {
        napi_throw_type_error(env, NULL, "Expected object");
        return NULL;
    }
    napi_value val;
    napi_create_int32(env, 99, &val);
    napi_set_named_property(env, args[0], "mutatedByNapi", val);
    napi_value undef;
    napi_get_undefined(env, &undef);
    return undef;
}

static napi_value ThrowErr(napi_env env, napi_callback_info info) {
    (void)info;
    napi_throw_error(env, "ERR_NAPI_BOOM", "Boom from C N-API addon");
    return NULL;
}

static napi_value CallCallback(napi_env env, napi_callback_info info) {
    size_t argc = 2;
    napi_value args[2];
    napi_get_cb_info(env, info, &argc, args, NULL, NULL);
    if (argc < 2) {
        napi_throw_type_error(env, "ERR_INVALID_ARG", "Expected (fn, arg)");
        return NULL;
    }
    napi_value undef;
    napi_get_undefined(env, &undef);
    napi_value res;
    if (napi_call_function(env, undef, args[0], 1, &args[1], &res) != napi_ok) {
        return NULL;
    }
    return res;
}

static napi_value MakeUpperBuffer(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value args[1];
    napi_get_cb_info(env, info, &argc, args, NULL, NULL);
    if (argc < 1) {
        napi_throw_type_error(env, "ERR_INVALID_ARG", "Expected Buffer");
        return NULL;
    }
    bool is_buf = false;
    napi_is_buffer(env, args[0], &is_buf);
    if (!is_buf) {
        napi_throw_type_error(env, "ERR_INVALID_ARG", "Expected Buffer");
        return NULL;
    }
    void* in_data = NULL;
    size_t len = 0;
    napi_get_buffer_info(env, args[0], &in_data, &len);

    void* out_data = NULL;
    napi_value out_buf;
    napi_create_buffer_copy(env, len, in_data, &out_data, &out_buf);
    uint8_t* bytes = (uint8_t*)out_data;
    for (size_t i = 0; i < len; i++) {
        if (bytes[i] >= 'a' && bytes[i] <= 'z') {
            bytes[i] = (uint8_t)(bytes[i] - ('a' - 'A'));
        }
    }
    return out_buf;
}

typedef struct {
    int32_t a;
    int32_t b;
    int32_t sum;
    napi_deferred deferred;
    napi_async_work work;
} AsyncAddData;

static void AsyncAddExecute(napi_env env, void* data) {
    (void)env;
    AsyncAddData* d = (AsyncAddData*)data;
    d->sum = d->a + d->b;
}

static void AsyncAddComplete(napi_env env, napi_status status, void* data) {
    (void)status;
    AsyncAddData* d = (AsyncAddData*)data;
    napi_value res;
    napi_create_int32(env, d->sum, &res);
    napi_resolve_deferred(env, d->deferred, res);
    napi_delete_async_work(env, d->work);
    free(d);
}

static napi_value AsyncAdd(napi_env env, napi_callback_info info) {
    size_t argc = 2;
    napi_value args[2];
    napi_get_cb_info(env, info, &argc, args, NULL, NULL);
    if (argc < 2) {
        napi_throw_type_error(env, "ERR_INVALID_ARG", "Expected 2 arguments");
        return NULL;
    }
    int32_t a = 0, b = 0;
    if (napi_get_value_int32(env, args[0], &a) != napi_ok ||
        napi_get_value_int32(env, args[1], &b) != napi_ok) {
        napi_throw_type_error(env, "ERR_INVALID_ARG", "Arguments must be numbers");
        return NULL;
    }

    AsyncAddData* d = (AsyncAddData*)malloc(sizeof(AsyncAddData));
    d->a = a;
    d->b = b;
    d->sum = 0;

    napi_value promise;
    napi_create_promise(env, &d->deferred, &promise);

    napi_value work_name;
    napi_create_string_utf8(env, "AsyncAdd", NAPI_AUTO_LENGTH, &work_name);
    napi_create_async_work(env, NULL, work_name, AsyncAddExecute, AsyncAddComplete, d, &d->work);
    napi_queue_async_work(env, d->work);
    return promise;
}

typedef struct {
    napi_threadsafe_function tsfn;
    int32_t value;
} TsfnThreadCtx;

static void TsfnCallJs(napi_env env, napi_value js_callback, void* context, void* data) {
    (void)context;
    int32_t* val = (int32_t*)data;
    napi_value undef;
    napi_get_undefined(env, &undef);
    napi_value arg;
    napi_create_int32(env, *val, &arg);
    free(val);
    napi_call_function(env, undef, js_callback, 1, &arg, NULL);
}

static void* TsfnWorkerThread(void* arg) {
    TsfnThreadCtx* ctx = (TsfnThreadCtx*)arg;
    int32_t* payload = (int32_t*)malloc(sizeof(int32_t));
    *payload = ctx->value * 2;
    napi_call_threadsafe_function(ctx->tsfn, payload, napi_tsfn_blocking);
    napi_release_threadsafe_function(ctx->tsfn, napi_tsfn_release);
    free(ctx);
    return NULL;
}

static napi_value ThreadsafeTest(napi_env env, napi_callback_info info) {
    size_t argc = 2;
    napi_value args[2];
    napi_get_cb_info(env, info, &argc, args, NULL, NULL);
    if (argc < 2) {
        napi_throw_type_error(env, "ERR_INVALID_ARG", "Expected (value, callback)");
        return NULL;
    }
    int32_t value = 0;
    if (napi_get_value_int32(env, args[0], &value) != napi_ok) {
        napi_throw_type_error(env, "ERR_INVALID_ARG", "First argument must be a number");
        return NULL;
    }

    napi_value name;
    napi_create_string_utf8(env, "ThreadsafeTest", NAPI_AUTO_LENGTH, &name);

    napi_threadsafe_function tsfn = NULL;
    if (napi_create_threadsafe_function(
            env, args[1], NULL, name, 0, 1, NULL, NULL, NULL, TsfnCallJs, &tsfn) != napi_ok) {
        napi_throw_error(env, "ERR_TSFN", "Failed to create threadsafe function");
        return NULL;
    }

    TsfnThreadCtx* ctx = (TsfnThreadCtx*)malloc(sizeof(TsfnThreadCtx));
    ctx->tsfn = tsfn;
    ctx->value = value;

    pthread_t tid;
    if (pthread_create(&tid, NULL, TsfnWorkerThread, ctx) != 0) {
        free(ctx);
        napi_release_threadsafe_function(tsfn, napi_tsfn_abort);
        napi_throw_error(env, "ERR_PTHREAD", "Failed to spawn pthread");
        return NULL;
    }
    pthread_detach(tid);

    napi_value undef;
    napi_get_undefined(env, &undef);
    return undef;
}

static napi_value Init(napi_env env, napi_value exports) {
    napi_property_descriptor props[] = {
        { "add", NULL, Add, NULL, NULL, NULL, 0, NULL },
        { "greet", NULL, Greet, NULL, NULL, NULL, 0, NULL },
        { "mutateObj", NULL, MutateObj, NULL, NULL, NULL, 0, NULL },
        { "throwErr", NULL, ThrowErr, NULL, NULL, NULL, 0, NULL },
        { "callCallback", NULL, CallCallback, NULL, NULL, NULL, 0, NULL },
        { "makeUpperBuffer", NULL, MakeUpperBuffer, NULL, NULL, NULL, 0, NULL },
        { "asyncAdd", NULL, AsyncAdd, NULL, NULL, NULL, 0, NULL },
        { "threadsafeTest", NULL, ThreadsafeTest, NULL, NULL, NULL, 0, NULL },
    };
    napi_define_properties(env, exports, 8, props);
    return exports;
}

static napi_module _module = {
    1,
    0,
    __FILE__,
    Init,
    "kod_test_addon",
    NULL,
    { NULL, NULL, NULL, NULL }
};

__attribute__((constructor))
static void _register_kod_test_addon(void) {
    napi_module_register(&_module);
}
