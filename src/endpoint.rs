/// Build a unique IPC endpoint name.
///
/// Unix: `/tmp/<prefix>-<tag>.sock`
/// Windows: `\\.\pipe\<prefix>-<tag>`
pub fn endpoint(prefix: &str, tag: u64) -> String {
    #[cfg(windows)]
    {
        format!(r"\\.\pipe\{}-{}", prefix, tag)
    }
    #[cfg(unix)]
    {
        format!("/tmp/{}-{}.sock", prefix, tag)
    }
}
