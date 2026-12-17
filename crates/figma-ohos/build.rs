fn main() {
    #[cfg(feature = "ohos-napi")]
    if std::env::var_os("OHOS_NDK_HOME").is_some() {
        napi_build_ohos::setup();
    }
}
