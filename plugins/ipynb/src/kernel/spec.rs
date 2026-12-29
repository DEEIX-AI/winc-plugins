//! 内核规范，按 Jupyter 使用的文件夹和顺序查找。

use std::collections::BTreeMap;
use std::env;
use std::path::{Path, PathBuf};

use serde_json::Value;

pub const NATIVE_KERNEL: &str = "python3";

/// 一个已安装的内核。
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub name: String,
    pub dir: PathBuf,
    pub argv: Vec<String>,
    pub display_name: String,
    pub language: String,
    pub env: Vec<(String, String)>,
    pub interrupt_message: bool,
}

/// 内核列表中显示的内核信息。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    pub display_name: String,
    pub language: String,
    pub detail: String,
}

fn home() -> Option<PathBuf> {
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// 用户存放 Jupyter 数据的文件夹。
pub fn data_dir() -> Option<PathBuf> {
    if let Some(dir) = env::var_os("JUPYTER_DATA_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    if cfg!(target_os = "macos") {
        return Some(home()?.join("Library").join("Jupyter"));
    }
    if cfg!(windows) {
        return env::var_os("APPDATA").map(|a| PathBuf::from(a).join("jupyter"));
    }
    let base = env::var_os("XDG_DATA_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| home().map(|h| h.join(".local").join("share")))?;
    Some(base.join("jupyter"))
}

/// 存放连接到运行中内核的文件的文件夹。
pub fn runtime_dir() -> Option<PathBuf> {
    if let Some(dir) = env::var_os("JUPYTER_RUNTIME_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    if cfg!(target_os = "linux")
        && let Some(dir) = env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty())
    {
        return Some(PathBuf::from(dir).join("jupyter"));
    }
    Some(data_dir()?.join("runtime"))
}

/// 在 `PATH` 各文件夹中第一个具有这些名字之一的文件。
fn find_in_path(names: &[&str]) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .find_map(|dir| names.iter().map(|n| dir.join(n)).find(|p| p.is_file()))
}

/// `PATH` 中第一个 `python3` 的路径。
pub fn python_on_path() -> Option<PathBuf> {
    find_in_path(if cfg!(windows) {
        &["python.exe", "python3.exe"]
    } else {
        &["python3"]
    })
}

/// 内核规范指定的程序。`PATH` 中没有的 `python` 或 `python3` 会换成两者中的另一个。
pub fn program(name: &str) -> String {
    let found = |n: &str| find_in_path(&[n, &format!("{n}.exe")]);
    match name {
        "python" | "python3" if found(name).is_none() => {
            let other = if name == "python" {
                "python3"
            } else {
                "python"
            };
            found(other).map_or_else(|| name.to_owned(), |p| p.to_string_lossy().into_owned())
        }
        _ => name.to_owned(),
    }
}

/// 可能存放内核的 Python 环境的前缀。
fn env_prefixes() -> Vec<PathBuf> {
    let mut prefixes: Vec<PathBuf> = Vec::new();
    let mut add = |p: PathBuf| {
        if !prefixes.contains(&p) {
            prefixes.push(p);
        }
    };
    if let Some(python) = python_on_path() {
        let up = |p: &Path| {
            let parent = p.parent()?;
            // Unix 上是 `bin`，Windows 环境中是 `Scripts`，Windows 安装中是文件夹本身。
            let name = parent.file_name()?.to_string_lossy().to_lowercase();
            if name == "bin" || name == "scripts" {
                parent.parent().map(Path::to_path_buf)
            } else {
                Some(parent.to_path_buf())
            }
        };
        if let Some(prefix) = up(&python) {
            add(prefix);
        }
        if let Ok(real) = python.canonicalize()
            && let Some(prefix) = up(&real)
        {
            add(prefix);
        }
    }
    for name in ["VIRTUAL_ENV", "CONDA_PREFIX"] {
        if let Some(dir) = env::var_os(name).filter(|d| !d.is_empty()) {
            add(PathBuf::from(dir));
        }
    }
    prefixes
}

/// 查找内核的文件夹，同名内核以第一个为准。
pub fn kernel_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut add = |p: PathBuf| {
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    };
    if let Some(path) = env::var_os("JUPYTER_PATH") {
        for p in env::split_paths(&path).filter(|p| !p.as_os_str().is_empty()) {
            add(p.join("kernels"));
        }
    }
    if let Some(data) = data_dir() {
        add(data.join("kernels"));
    }
    for prefix in env_prefixes() {
        add(prefix.join("share").join("jupyter").join("kernels"));
    }
    if cfg!(windows) {
        if let Some(data) = env::var_os("PROGRAMDATA") {
            add(PathBuf::from(data).join("jupyter").join("kernels"));
        }
    } else {
        add(PathBuf::from("/usr/local/share/jupyter/kernels"));
        add(PathBuf::from("/usr/share/jupyter/kernels"));
    }
    dirs
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        })
}

fn read_spec(name: &str, dir: &Path) -> Option<Spec> {
    parse(
        name,
        dir,
        &std::fs::read_to_string(dir.join("kernel.json")).ok()?,
    )
}

/// 读取文件夹 `dir` 中 `kernel.json` 的内容 `text`。
pub fn parse(name: &str, dir: &Path, text: &str) -> Option<Spec> {
    let json: Value = serde_json::from_str(text).ok()?;
    let argv: Vec<String> = json["argv"]
        .as_array()?
        .iter()
        .filter_map(|a| a.as_str().map(str::to_owned))
        .collect();
    if argv.is_empty() {
        return None;
    }
    let env = json["env"]
        .as_object()
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    Some(Spec {
        name: name.to_owned(),
        dir: dir.to_path_buf(),
        argv,
        display_name: json["display_name"].as_str().unwrap_or(name).to_owned(),
        language: json["language"].as_str().unwrap_or("").to_owned(),
        env,
        interrupt_message: json["interrupt_mode"] == "message",
    })
}

/// 通过搜索路径中的 `python3` 运行 Python 的内核，即使没有为它安装内核也可用。
fn native_spec() -> Option<Spec> {
    let python = python_on_path()?;
    Some(Spec {
        name: NATIVE_KERNEL.to_owned(),
        dir: PathBuf::new(),
        argv: vec![
            python.to_string_lossy().into_owned(),
            "-m".to_owned(),
            "ipykernel_launcher".to_owned(),
            "-f".to_owned(),
            "{connection_file}".to_owned(),
        ],
        display_name: "Python 3 (ipykernel)".to_owned(),
        language: "python".to_owned(),
        env: Vec::new(),
        interrupt_message: cfg!(windows),
    })
}

/// 给定环境根目录，返回其中的 Python 解释器路径。
fn env_python(root: &Path) -> Option<PathBuf> {
    let candidates: &[&[&str]] = if cfg!(windows) {
        &[&["Scripts", "python.exe"], &["python.exe"]]
    } else {
        &[&["bin", "python3"], &["bin", "python"]]
    };
    candidates
        .iter()
        .map(|parts| {
            let mut p = root.to_path_buf();
            for part in *parts {
                p.push(part);
            }
            p
        })
        .find(|p| p.is_file())
}

pub fn python_spec(name: String, display_name: String, python: &Path) -> Spec {
    Spec {
        name,
        dir: PathBuf::new(),
        argv: vec![
            python.to_string_lossy().into_owned(),
            "-m".to_owned(),
            "ipykernel_launcher".to_owned(),
            "-f".to_owned(),
            "{connection_file}".to_owned(),
        ],
        display_name,
        language: "python".to_owned(),
        env: Vec::new(),
        interrupt_message: cfg!(windows),
    }
}

/// 生成可用于内核标识的合法名称。
pub fn slug(raw: &str) -> String {
    let mut out = String::new();
    for b in raw.bytes() {
        let c = b.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-') {
            out.push(c as char);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "env".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// 用于去重的 Python 环境键：虚拟环境与 Conda 环境按其环境根目录标识（避免把指向系统
/// Python 的软链接误判为同一环境），普通解释器按真实可执行文件路径去重。
fn python_identity(python: &Path) -> PathBuf {
    if let Some(bin_dir) = python.parent() {
        let dir_name = bin_dir
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase());
        let env_root = match dir_name.as_deref() {
            Some("bin" | "scripts") => bin_dir.parent().unwrap_or(bin_dir),
            _ => bin_dir,
        };
        if env_root.join("pyvenv.cfg").is_file() || env_root.join("conda-meta").is_dir() {
            return env_root
                .canonicalize()
                .unwrap_or_else(|_| env_root.to_path_buf());
        }
    }
    python
        .canonicalize()
        .unwrap_or_else(|_| python.to_path_buf())
}

/// 发现项目目录、Conda、pyenv 等处的 Python 虚拟环境。
fn discover_python_envs(notebook_dir: Option<&Path>) -> Vec<(String, String, PathBuf)> {
    let mut envs: Vec<(String, String, PathBuf)> = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut push = |key_hint: &str, label: String, python: PathBuf| {
        let key_path = python_identity(&python);
        if seen.contains(&key_path) {
            return;
        }
        seen.push(key_path);
        envs.push((slug(key_hint), label, python));
    };

    // 1. 笔记本所在目录及上层项目目录中的本地虚拟环境（优先显示）。
    if let Some(start) = notebook_dir {
        let mut dir = Some(start);
        for depth in 0..4 {
            let Some(current) = dir else { break };
            for name in [".venv", "venv", ".env", "env"] {
                let root = current.join(name);
                if let Some(py) = env_python(&root) {
                    let display = if depth == 0 {
                        format!("Python ({name})")
                    } else {
                        let folder = current
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("project");
                        format!("Python ({folder}/{name})")
                    };
                    push(&format!("venv-{depth}-{name}"), display, py);
                }
            }
            dir = current.parent();
        }
    }

    // 2. 当前进程激活的 VIRTUAL_ENV / CONDA_PREFIX。
    for var in ["VIRTUAL_ENV", "CONDA_PREFIX"] {
        if let Some(dir) = env::var_os(var).filter(|d| !d.is_empty()) {
            let root = PathBuf::from(dir);
            if let Some(py) = env_python(&root) {
                let tag = root.file_name().and_then(|n| n.to_str()).unwrap_or(var);
                push(&format!("active-{tag}"), format!("Python ({tag})"), py);
            }
        }
    }

    // 3. Conda / Mamba 与 pyenv 环境。
    if let Some(home) = home() {
        let mut conda_roots = vec![
            home.join("miniconda3"),
            home.join("anaconda3"),
            home.join("miniforge3"),
            home.join("mambaforge"),
            home.join(".conda"),
        ];
        if cfg!(target_os = "macos") {
            conda_roots.push(PathBuf::from("/opt/homebrew/Caskroom/miniconda/base"));
            conda_roots.push(PathBuf::from("/opt/homebrew/Caskroom/miniforge/base"));
            conda_roots.push(PathBuf::from("/opt/anaconda3"));
        }
        for root in conda_roots {
            if let Some(py) = env_python(&root) {
                let base_name = root.file_name().and_then(|n| n.to_str()).unwrap_or("conda");
                push(
                    &format!("conda-{base_name}"),
                    format!("Python (conda: {base_name})"),
                    py,
                );
            }
            let envs_dir = root.join("envs");
            if let Ok(entries) = std::fs::read_dir(&envs_dir) {
                let mut entries: Vec<_> = entries.flatten().collect();
                entries.sort_by_key(|e| e.file_name());
                for entry in entries.into_iter().take(64) {
                    let path = entry.path();
                    if !path.is_dir() {
                        continue;
                    }
                    if let Some(py) = env_python(&path) {
                        let env_name = entry.file_name().to_string_lossy().into_owned();
                        push(
                            &format!("conda-{env_name}"),
                            format!("Python (conda: {env_name})"),
                            py,
                        );
                    }
                }
            }
        }

        let pyenv_versions = home.join(".pyenv").join("versions");
        if let Ok(entries) = std::fs::read_dir(&pyenv_versions) {
            let mut entries: Vec<_> = entries.flatten().collect();
            entries.sort_by_key(|e| e.file_name());
            for entry in entries.into_iter().take(64) {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let ver = entry.file_name().to_string_lossy().into_owned();
                if let Some(py) = env_python(&path) {
                    push(
                        &format!("pyenv-{ver}"),
                        format!("Python (pyenv: {ver})"),
                        py,
                    );
                }
            }
        }
    }

    envs
}

/// 环境 `hint` 的名称，与 `found` 中的都不同。
pub fn free_name(found: &BTreeMap<String, Spec>, hint: &str) -> String {
    let mut key = format!("py-{hint}");
    let mut n = 2usize;
    while found.contains_key(&key) {
        key = format!("py-{hint}-{n}");
        n += 1;
    }
    key
}

/// 按名称列出所有已安装的内核以及与 `notebook_dir` 相关的 Python 环境。
pub fn find_all_for(notebook_dir: Option<&Path>) -> BTreeMap<String, Spec> {
    let mut found = BTreeMap::new();
    let mut seen_python: Vec<PathBuf> = Vec::new();
    for dir in kernel_dirs() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut names: Vec<_> = entries.flatten().collect();
        names.sort_by_key(|e| e.file_name());
        for entry in names {
            let folder = entry.file_name().to_string_lossy().into_owned();
            if folder.starts_with('.') || !entry.path().is_dir() {
                continue;
            }
            let name = folder.to_lowercase();
            if !valid_name(&name) || found.contains_key(&name) {
                continue;
            }
            if let Some(spec) = read_spec(&name, &entry.path()) {
                if let Some(bin) = spec.argv.first() {
                    let p = PathBuf::from(program(bin));
                    if p.is_file() {
                        seen_python.push(python_identity(&p));
                    }
                }
                found.insert(name, spec);
            }
        }
    }
    if !found.contains_key(NATIVE_KERNEL)
        && let Some(spec) = native_spec()
    {
        if let Some(bin) = spec.argv.first() {
            let p = PathBuf::from(bin);
            seen_python.push(python_identity(&p));
        }
        found.insert(NATIVE_KERNEL.to_owned(), spec);
    }
    for (hint, display_name, python) in discover_python_envs(notebook_dir) {
        let identity = python_identity(&python);
        if seen_python.contains(&identity) {
            continue;
        }
        seen_python.push(identity);
        let key = free_name(&found, &hint);
        found.insert(key.clone(), python_spec(key, display_name, &python));
    }
    found
}

/// 列出内核及与 `notebook_dir` 相关的 Python 环境。
pub fn list_for(notebook_dir: Option<&Path>) -> BTreeMap<String, Info> {
    let mut infos = infos(&find_all_for(notebook_dir));
    for info in infos.values_mut() {
        info.detail = program(&info.detail);
    }
    infos
}

/// 内核列表中显示的 `specs`。
pub fn infos(specs: &BTreeMap<String, Spec>) -> BTreeMap<String, Info> {
    let info = |spec: &Spec| Info {
        display_name: spec.display_name.clone(),
        language: spec.language.clone(),
        detail: spec.argv[0].clone(),
    };
    specs
        .iter()
        .map(|(name, spec)| (name.clone(), info(spec)))
        .collect()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn venv_symlink_stays_distinct_from_base_python() {
        let root = std::env::temp_dir().join(format!(
            "winc-ipynb-venv-test-{}",
            crate::util::random_hex(8)
        ));
        let base_bin = root.join("base").join("bin");
        let venv_root = root.join("project").join(".venv");
        let venv_bin = venv_root.join("bin");
        std::fs::create_dir_all(&base_bin).unwrap();
        std::fs::create_dir_all(&venv_bin).unwrap();
        let base_py = base_bin.join("python3");
        std::fs::write(&base_py, "").unwrap();
        std::fs::write(venv_root.join("pyvenv.cfg"), "home = /base/bin\n").unwrap();
        let venv_py = venv_bin.join("python3");
        std::os::unix::fs::symlink(&base_py, &venv_py).unwrap();

        assert_ne!(python_identity(&base_py), python_identity(&venv_py));
        let _ = std::fs::remove_dir_all(&root);
    }
}
