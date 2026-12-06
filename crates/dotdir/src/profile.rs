use std::{env, path::PathBuf};

const DIRECTORY_NAME: &str = "DotDir";

pub(crate) fn config() -> PathBuf {
    env::var_os("DOTDIR_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            dirs::config_dir()
                .unwrap_or_else(env::temp_dir)
                .join(DIRECTORY_NAME)
        })
}

pub(crate) fn cache() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(env::temp_dir)
        .join(DIRECTORY_NAME)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn uses_dotdir_directories_and_respects_the_config_override() {
        if let Some(override_path) = env::var_os("DOTDIR_CONFIG_DIR") {
            assert_eq!(config(), PathBuf::from(override_path));
        } else {
            assert_eq!(config().file_name(), Some(OsStr::new("DotDir")));
            assert_eq!(
                config().parent(),
                Some(dirs::config_dir().unwrap_or_else(env::temp_dir).as_path())
            );
        }
        assert_eq!(cache().file_name(), Some(OsStr::new("DotDir")));
    }
}
