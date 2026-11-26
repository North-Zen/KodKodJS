//! Node-API (N-API) C ABI interface stubs.

pub struct NapiEnv {
    // Pointer to JS context wrapper
}

impl NapiEnv {
    pub fn new() -> Self {
        Self {}
    }
}
