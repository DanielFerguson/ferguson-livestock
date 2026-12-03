use laravel::config::Section;

#[derive(Debug, Clone, Section)]
pub struct ResponseCacheConfig {
    #[env("RESPONSE_CACHE_ENABLED", default = true)]
    pub enabled: bool,

    #[env("CACHE_BYPASS_HEADER_NAME")]
    pub bypass_header_name: Option<String>,

    #[env("CACHE_BYPASS_HEADER_VALUE")]
    pub bypass_header_value: Option<String>,
}
