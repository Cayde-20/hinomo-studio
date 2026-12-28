use std::{env, path::PathBuf, process::Command};

pub fn python() -> PathBuf {
    env::var_os("HINOMO_PYTHON")
        .map(PathBuf::from)
        .unwrap_or_else(|| "python".into())
}

pub fn available(needs_ffmpeg: bool) -> bool {
    let strict =
        env::var("HINOMO_STRICT_TESTS").is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    let missing = |reason: String| {
        if strict {
            panic!("HINOMO_STRICT_TESTS: {reason}");
        }
        eprintln!("SKIP: {reason}");
        false
    };
    let interpreter = python();
    let error = match Command::new(&interpreter)
        .args(["-c", "import av, cv2, numpy"])
        .output()
    {
        Ok(output) if output.status.success() => None,
        Ok(output) => Some(String::from_utf8_lossy(&output.stderr).trim().to_owned()),
        Err(error) => Some(error.to_string()),
    };
    if let Some(error) = error {
        let setting = if env::var_os("HINOMO_PYTHON").is_some() {
            "HINOMO_PYTHON"
        } else {
            "HINOMO_PYTHON unset, fallback"
        };
        return missing(format!(
            "{setting} {} needs av, cv2, numpy: {error}",
            interpreter.display()
        ));
    }
    if needs_ffmpeg || strict {
        for tool in ["ffmpeg", "ffprobe"] {
            if !Command::new(tool)
                .arg("-version")
                .output()
                .is_ok_and(|output| output.status.success())
            {
                return missing(format!("{tool} -version failed; check PATH for {tool}"));
            }
        }
    }
    true
}
