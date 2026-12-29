use std::path::Path;
use tokio::sync::watch;

fn parse_env_line(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let trimmed = trimmed.strip_prefix("export ").unwrap_or(trimmed).trim();
    let (k, v) = trimmed.split_once('=')?;
    let key = k.trim();
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let mut val = v.trim().to_string();
    if val.len() >= 2
        && ((val.starts_with('"') && val.ends_with('"'))
            || (val.starts_with('\'') && val.ends_with('\'')))
    {
        val = val[1..val.len() - 1].to_string();
    }
    Some((key.to_string(), val))
}

fn load_dotenv_single_threaded(path: &Path) {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return;
    };
    for line in raw.lines() {
        let Some((key, val)) = parse_env_line(line) else {
            continue;
        };
        if std::env::var_os(&key).is_none() {
            // Safety: invoked synchronously in main() before Tokio runtime starts.
            unsafe {
                std::env::set_var(&key, val);
            }
        }
    }
}

fn main() {
    if let Ok(env_path) = std::env::var("DUALSUB_ENV_FILE")
        && !env_path.trim().is_empty()
    {
        load_dotenv_single_threaded(Path::new(&env_path));
    } else {
        load_dotenv_single_threaded(Path::new(".env"));
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let (tx, rx) = watch::channel(false);
        let ctrl_c = async move {
            let _ = tokio::signal::ctrl_c().await;
            let _ = tx.send(true);
        };
        tokio::spawn(ctrl_c);

        if let Err(err) = dualsub_stremio::serve(rx).await {
            eprintln!("dualsub-stremio error: {err}");
            std::process::exit(1);
        }
    });
}
