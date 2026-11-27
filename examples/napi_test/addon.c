#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
#include <string.h>
#include <stdio.h>

typedef struct napi_env__* napi_env;
typedef struct napi_value__* napi_value;
typedef struct napi_callback_info__* napi_callback_info;
typedef int napi_status;
typedef int napi_valuetype;

#define NAPI_AUTO_LENGTH ((size_t)-1)

enum {
    napi_ok = 0,
    napi_number = 3,
    napi_string = 4,
    napi_object = 6
};

typedef napi_value (*napi_callback)(napi_env env, napi_callback_info info);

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

static napi_value Init(napi_env env, napi_value exports) {
    napi_property_descriptor props[] = {
        { "add", NULL, Add, NULL, NULL, NULL, 0, NULL },
        { "greet", NULL, Greet, NULL, NULL, NULL, 0, NULL },
        { "mutateObj", NULL, MutateObj, NULL, NULL, NULL, 0, NULL },
        { "throwErr", NULL, ThrowErr, NULL, NULL, NULL, 0, NULL },
    };
    napi_define_properties(env, exports, 4, props);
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
