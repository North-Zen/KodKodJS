#include <node_api.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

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

/* --- Escapable handle scope test --- */
static napi_value EscapeScopeMakeString(napi_env env, napi_callback_info info) {
    (void)info;
    napi_escapable_handle_scope scope;
    if (napi_open_escapable_handle_scope(env, &scope) != napi_ok) {
        napi_throw_error(env, "ERR_SCOPE", "Failed to open escapable handle scope");
        return NULL;
    }
    napi_value inner;
    napi_create_string_utf8(env, "escaped_ok", NAPI_AUTO_LENGTH, &inner);
    napi_value escaped = NULL;
    if (napi_escape_handle(env, scope, inner, &escaped) != napi_ok) {
        napi_close_escapable_handle_scope(env, scope);
        napi_throw_error(env, "ERR_ESCAPE", "Failed to escape handle");
        return NULL;
    }
    napi_close_escapable_handle_scope(env, scope);
    return escaped;
}

/* --- TypedArray test --- */
static napi_value SumInt32TypedArray(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value args[1];
    napi_get_cb_info(env, info, &argc, args, NULL, NULL);
    bool is_ta = false;
    if (argc < 1 || napi_is_typedarray(env, args[0], &is_ta) != napi_ok || !is_ta) {
        napi_throw_type_error(env, "ERR_INVALID_ARG", "Expected TypedArray");
        return NULL;
    }
    napi_typedarray_type ta_type;
    size_t len = 0;
    void* data = NULL;
    napi_value arraybuf = NULL;
    size_t byte_offset = 0;
    if (napi_get_typedarray_info(env, args[0], &ta_type, &len, &data, &arraybuf, &byte_offset) != napi_ok ||
        ta_type != napi_int32_array || data == NULL) {
        napi_throw_type_error(env, "ERR_INVALID_ARG", "Expected Int32Array");
        return NULL;
    }
    const int32_t* ints = (const int32_t*)data;
    int32_t sum = 0;
    for (size_t i = 0; i < len; i++) {
        sum += ints[i];
    }
    napi_value res;
    napi_create_int32(env, sum, &res);
    return res;
}

static napi_value MakeInt32TypedArray(napi_env env, napi_callback_info info) {
    (void)info;
    void* data = NULL;
    napi_value ab = NULL;
    if (napi_create_arraybuffer(env, 3 * sizeof(int32_t), &data, &ab) != napi_ok || data == NULL) {
        napi_throw_error(env, "ERR_AB", "Failed to create ArrayBuffer");
        return NULL;
    }
    int32_t* ints = (int32_t*)data;
    ints[0] = 10;
    ints[1] = 20;
    ints[2] = 30;
    napi_value ta = NULL;
    if (napi_create_typedarray(env, napi_int32_array, 3, ab, 0, &ta) != napi_ok) {
        napi_throw_error(env, "ERR_TA", "Failed to create Int32Array");
        return NULL;
    }
    return ta;
}

/* --- Class + Wrap test --- */
typedef struct {
    int32_t value;
} CounterData;

static void CounterFinalize(napi_env env, void* finalize_data, void* finalize_hint) {
    (void)env;
    (void)finalize_hint;
    free(finalize_data);
}

static napi_value CounterConstructor(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value args[1];
    napi_value this_arg = NULL;
    napi_get_cb_info(env, info, &argc, args, &this_arg, NULL);

    int32_t init = 0;
    if (argc >= 1) {
        napi_get_value_int32(env, args[0], &init);
    }

    CounterData* data = (CounterData*)malloc(sizeof(CounterData));
    data->value = init;
    if (napi_wrap(env, this_arg, data, CounterFinalize, NULL, NULL) != napi_ok) {
        free(data);
        napi_throw_error(env, "ERR_WRAP", "Failed to wrap Counter instance");
        return NULL;
    }
    return this_arg;
}

static napi_value CounterIncrement(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value args[1];
    napi_value this_arg = NULL;
    napi_get_cb_info(env, info, &argc, args, &this_arg, NULL);

    int32_t delta = 1;
    if (argc >= 1) {
        napi_get_value_int32(env, args[0], &delta);
    }

    CounterData* data = NULL;
    if (napi_unwrap(env, this_arg, (void**)&data) != napi_ok || data == NULL) {
        napi_throw_error(env, "ERR_UNWRAP", "Failed to unwrap Counter");
        return NULL;
    }
    data->value += delta;
    napi_value res;
    napi_create_int32(env, data->value, &res);
    return res;
}

static napi_value CounterGetValue(napi_env env, napi_callback_info info) {
    napi_value this_arg = NULL;
    napi_get_cb_info(env, info, NULL, NULL, &this_arg, NULL);
    CounterData* data = NULL;
    if (napi_unwrap(env, this_arg, (void**)&data) != napi_ok || data == NULL) {
        napi_throw_error(env, "ERR_UNWRAP", "Failed to unwrap Counter");
        return NULL;
    }
    napi_value res;
    napi_create_int32(env, data->value, &res);
    return res;
}

static napi_value RemoveCounterWrap(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value args[1];
    napi_get_cb_info(env, info, &argc, args, NULL, NULL);
    void* removed = NULL;
    if (argc < 1 || napi_remove_wrap(env, args[0], &removed) != napi_ok) {
        napi_throw_error(env, "ERR_REMOVE_WRAP", "Failed to remove wrap");
        return NULL;
    }
    CounterData* data = (CounterData*)removed;
    int32_t last_val = data ? data->value : -1;
    free(data);
    napi_value res;
    napi_create_int32(env, last_val, &res);
    return res;
}

/* --- Async work + Promise --- */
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

/* --- Threadsafe function & abort --- */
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

static napi_value ThreadsafeAbortTest(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value args[1];
    napi_get_cb_info(env, info, &argc, args, NULL, NULL);
    if (argc < 1) {
        napi_throw_type_error(env, "ERR_INVALID_ARG", "Expected callback");
        return NULL;
    }

    napi_value name;
    napi_create_string_utf8(env, "ThreadsafeAbortTest", NAPI_AUTO_LENGTH, &name);

    napi_threadsafe_function tsfn = NULL;
    if (napi_create_threadsafe_function(
            env, args[0], NULL, name, 0, 2, NULL, NULL, NULL, TsfnCallJs, &tsfn) != napi_ok) {
        napi_throw_error(env, "ERR_TSFN", "Failed to create threadsafe function");
        return NULL;
    }

    napi_status rel_status = napi_release_threadsafe_function(tsfn, napi_tsfn_abort);
    if (rel_status != napi_ok) {
        napi_throw_error(env, "ERR_TSFN_ABORT", "Failed to abort threadsafe function");
        return NULL;
    }

    int32_t dummy = 7;
    napi_status call_status = napi_call_threadsafe_function(tsfn, &dummy, napi_tsfn_nonblocking);
    napi_release_threadsafe_function(tsfn, napi_tsfn_release);
    napi_value res;
    napi_create_int32(env, (int32_t)call_status, &res);
    return res;
}

static napi_value GetVersion(napi_env env, napi_callback_info info) {
    (void)info;
    uint32_t version = 0;
    if (napi_get_version(env, &version) != napi_ok) {
        napi_throw_error(env, "ERR_VERSION", "napi_get_version failed");
        return NULL;
    }
    napi_value res;
    napi_create_uint32(env, version, &res);
    return res;
}

static napi_value Init(napi_env env, napi_value exports) {
    napi_property_descriptor counter_props[] = {
        { "increment", NULL, CounterIncrement, NULL, NULL, NULL, napi_default, NULL },
        { "getValue", NULL, CounterGetValue, NULL, NULL, NULL, napi_default, NULL },
    };
    napi_value counter_ctor = NULL;
    if (napi_define_class(
            env,
            "Counter",
            NAPI_AUTO_LENGTH,
            CounterConstructor,
            NULL,
            2,
            counter_props,
            &counter_ctor) != napi_ok) {
        return NULL;
    }

    napi_property_descriptor props[] = {
        { "add", NULL, Add, NULL, NULL, NULL, napi_default, NULL },
        { "greet", NULL, Greet, NULL, NULL, NULL, napi_default, NULL },
        { "mutateObj", NULL, MutateObj, NULL, NULL, NULL, napi_default, NULL },
        { "throwErr", NULL, ThrowErr, NULL, NULL, NULL, napi_default, NULL },
        { "callCallback", NULL, CallCallback, NULL, NULL, NULL, napi_default, NULL },
        { "makeUpperBuffer", NULL, MakeUpperBuffer, NULL, NULL, NULL, napi_default, NULL },
        { "escapeScopeMakeString", NULL, EscapeScopeMakeString, NULL, NULL, NULL, napi_default, NULL },
        { "sumInt32TypedArray", NULL, SumInt32TypedArray, NULL, NULL, NULL, napi_default, NULL },
        { "makeInt32TypedArray", NULL, MakeInt32TypedArray, NULL, NULL, NULL, napi_default, NULL },
        { "removeCounterWrap", NULL, RemoveCounterWrap, NULL, NULL, NULL, napi_default, NULL },
        { "asyncAdd", NULL, AsyncAdd, NULL, NULL, NULL, napi_default, NULL },
        { "threadsafeTest", NULL, ThreadsafeTest, NULL, NULL, NULL, napi_default, NULL },
        { "threadsafeAbortTest", NULL, ThreadsafeAbortTest, NULL, NULL, NULL, napi_default, NULL },
        { "getVersion", NULL, GetVersion, NULL, NULL, NULL, napi_default, NULL },
        { "Counter", NULL, NULL, NULL, NULL, counter_ctor, napi_default, NULL },
    };
    napi_define_properties(env, exports, sizeof(props) / sizeof(props[0]), props);
    return exports;
}

NAPI_MODULE(NODE_GYP_MODULE_NAME, Init)
