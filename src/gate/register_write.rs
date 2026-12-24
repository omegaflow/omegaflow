use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::json::{jstr, parse_json};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteGateRefusal {
    pub rule: &'static str,
    pub detail: String,
}

fn refusal(rule: &'static str, detail: String) -> WriteGateRefusal {
    WriteGateRefusal { rule, detail }
}

fn normalize_path(path: &str) -> Option<String> {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    let absolute = trimmed.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for segment in trimmed.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() && !absolute {
                    return None;
                }
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        return None;
    }
    let joined = parts.join("/");
    if absolute {
        Some(format!("/{joined}"))
    } else {
        Some(joined)
    }
}

fn normalize_relative(path: &str) -> Option<String> {
    let normalized = normalize_path(path)?;
    if normalized.starts_with('/') {
        return None;
    }
    Some(normalized)
}

#[derive(Clone, Debug)]
pub struct RegisterPolicy {
    paths: BTreeSet<String>,
}

impl RegisterPolicy {
    pub fn parse(text: &str) -> RegisterPolicy {
        let mut paths = BTreeSet::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some(key) = normalize_relative(trimmed) {
                paths.insert(key);
            }
        }
        RegisterPolicy { paths }
    }

    pub fn from_paths<I, S>(paths: I) -> RegisterPolicy
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut set = BTreeSet::new();
        for path in paths {
            if let Some(key) = normalize_relative(path.as_ref()) {
                set.insert(key);
            }
        }
        RegisterPolicy { paths: set }
    }

    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    pub fn match_key(&self, path: &str) -> Option<String> {
        if self.paths.is_empty() {
            return None;
        }
        let normalized = normalize_path(path)?;
        if self.paths.contains(&normalized) {
            return Some(normalized);
        }
        if normalized.starts_with('/') {
            for key in &self.paths {
                if normalized.ends_with(&format!("/{key}")) {
                    return Some(key.clone());
                }
            }
        }
        None
    }

    pub fn contains(&self, path: &str) -> bool {
        self.match_key(path).is_some()
    }
}

pub fn repository_policy() -> RegisterPolicy {
    RegisterPolicy::parse(include_str!("register_write_scope.tsv"))
}

const DIRECT_TOOLS: [&str; 4] = ["edit", "write", "patch", "multiedit"];

pub fn direct_tool_violation_with(
    policy: &RegisterPolicy,
    tool: &str,
    args_json: &str,
) -> Option<WriteGateRefusal> {
    if !DIRECT_TOOLS.contains(&tool) {
        return None;
    }
    let Some(obj) = parse_json(args_json) else {
        return Some(refusal(
            "register-write-unidentified",
            "the tool call carries no readable path; the register gate refuses an unidentified direct write"
                .to_string(),
        ));
    };
    let path = jstr(&obj, "filePath")
        .or_else(|| jstr(&obj, "path"))
        .or_else(|| jstr(&obj, "file"));
    let Some(path) = path else {
        return Some(refusal(
            "register-write-unidentified",
            "the tool call carries no path; the register gate refuses an unidentified direct write"
                .to_string(),
        ));
    };
    let Some(key) = policy.match_key(&path) else {
        return None;
    };
    Some(refusal(
        "register-write-direct",
        format!(
            "direct {tool} on {key} is refused; the register changes only through the mediated register write gate"
        ),
    ))
}

pub fn direct_tool_violation(tool: &str, args_json: &str) -> Option<WriteGateRefusal> {
    direct_tool_violation_with(&repository_policy(), tool, args_json)
}

pub trait RegisterValidator {
    fn check(&self, path: &str, current: &str, proposed: &str) -> Result<(), Vec<String>>;
}

impl<F> RegisterValidator for F
where
    F: Fn(&str, &str, &str) -> Result<(), Vec<String>>,
{
    fn check(&self, path: &str, current: &str, proposed: &str) -> Result<(), Vec<String>> {
        self(path, current, proposed)
    }
}

#[derive(Debug)]
pub struct RegisterProposal {
    key: String,
    base: Vec<u8>,
    proposed: String,
}

impl RegisterProposal {
    pub fn path(&self) -> &str {
        &self.key
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitReceipt {
    pub path: String,
    pub bytes: usize,
}

pub struct RegisterWriteGate<V> {
    policy: RegisterPolicy,
    root: PathBuf,
    validator: V,
}

fn target_metadata(target: &Path, key: &str) -> Result<fs::Metadata, WriteGateRefusal> {
    let metadata = fs::symlink_metadata(target).map_err(|e| {
        refusal(
            "register-write-target-absent",
            format!("{key} is not readable as a register file: {e}"),
        )
    })?;
    if metadata.file_type().is_symlink() {
        return Err(refusal(
            "register-write-target-symlink",
            format!("{key} is a symlink; the gate writes only a regular register file"),
        ));
    }
    if !metadata.file_type().is_file() {
        return Err(refusal(
            "register-write-target-not-regular",
            format!("{key} is not a regular file"),
        ));
    }
    Ok(metadata)
}

fn temporary_target(parent: &Path, name: &str) -> Result<(PathBuf, File), String> {
    let nanos = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_nanos(),
        Err(_) => 0,
    };
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    for attempt in 0..16u64 {
        let candidate = parent.join(format!(
            ".{name}.{}.{}.{}.tmp",
            std::process::id(),
            nanos,
            seq + attempt
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(format!(
                    "exclusive temporary file for {name} beside the register: {e}"
                ));
            }
        }
    }
    Err(format!(
        "no exclusive temporary file for {name} beside the register"
    ))
}

fn write_atomic(path: &Path, permissions: &fs::Permissions, data: &[u8]) -> Result<(), String> {
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let name = match path.file_name().and_then(|n| n.to_str()) {
        Some(n) if !n.is_empty() => n,
        _ => return Err("the register path carries no file name".to_string()),
    };
    let (tmp, mut file) = temporary_target(parent, name)?;
    let outcome = (|| -> Result<(), std::io::Error> {
        file.write_all(data)?;
        file.sync_all()?;
        file.set_permissions(permissions.clone())?;
        drop(file);
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if let Err(e) = outcome {
        let _ = fs::remove_file(&tmp);
        return Err(format!("atomic replace of {name}: {e}"));
    }
    Ok(())
}

impl<V: RegisterValidator> RegisterWriteGate<V> {
    pub fn new(policy: RegisterPolicy, root: impl Into<PathBuf>, validator: V) -> Self {
        RegisterWriteGate {
            policy,
            root: root.into(),
            validator,
        }
    }

    pub fn repository(root: impl Into<PathBuf>, validator: V) -> Self {
        RegisterWriteGate::new(repository_policy(), root, validator)
    }

    pub fn policy(&self) -> &RegisterPolicy {
        &self.policy
    }

    fn target(&self, key: &str) -> PathBuf {
        self.root.join(key)
    }

    pub fn propose(
        &self,
        path: &str,
        proposed: &str,
    ) -> Result<RegisterProposal, WriteGateRefusal> {
        let Some(key) = self.policy.match_key(path) else {
            return Err(refusal(
                "register-write-unscoped",
                format!("{path} is outside the register write scope"),
            ));
        };
        let target = self.target(&key);
        target_metadata(&target, &key)?;
        let base = fs::read(&target).map_err(|e| {
            refusal(
                "register-write-target-absent",
                format!("{key} is not readable as a register file: {e}"),
            )
        })?;
        let current = std::str::from_utf8(&base).map_err(|e| {
            refusal(
                "register-write-target-encoding",
                format!("{key} is not UTF-8 text: {e}"),
            )
        })?;
        if let Err(reasons) = self.validator.check(&key, current, proposed) {
            let detail = if reasons.is_empty() {
                format!("the validator refused the proposed block for {key}")
            } else {
                format!(
                    "the proposed block for {key} is refused: {}",
                    reasons.join("; ")
                )
            };
            return Err(refusal("register-write-invalid-block", detail));
        }
        Ok(RegisterProposal {
            key,
            base,
            proposed: proposed.to_string(),
        })
    }

    pub fn commit(&self, proposal: RegisterProposal) -> Result<CommitReceipt, WriteGateRefusal> {
        let Some(key) = self.policy.match_key(&proposal.key) else {
            return Err(refusal(
                "register-write-unscoped",
                format!("{} is outside the register write scope", proposal.key),
            ));
        };
        if key != proposal.key {
            return Err(refusal(
                "register-write-unscoped",
                format!("{} is not a normalized register path", proposal.key),
            ));
        }
        let target = self.target(&key);
        let metadata = target_metadata(&target, &key)?;
        let current = fs::read(&target).map_err(|e| {
            refusal(
                "register-write-target-absent",
                format!("{key} is not readable as a register file: {e}"),
            )
        })?;
        if current != proposal.base {
            return Err(refusal(
                "register-write-base-moved",
                format!(
                    "{key} changed after the proposal was validated; the proposed block is refused"
                ),
            ));
        }
        let bytes = proposal.proposed.len();
        write_atomic(
            &target,
            &metadata.permissions(),
            proposal.proposed.as_bytes(),
        )
        .map_err(|detail| refusal("register-write-atomic", detail))?;
        Ok(CommitReceipt { path: key, bytes })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "omegaflow_register_gate_{}_{}",
            std::process::id(),
            tag
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("phi")).unwrap();
        fs::write(root.join("phi/sources.tsv"), "title old\n").unwrap();
        root
    }

    fn policy() -> RegisterPolicy {
        RegisterPolicy::from_paths(["phi/sources.tsv"])
    }

    fn accepts_title(path: &str, _current: &str, proposed: &str) -> Result<(), Vec<String>> {
        if path != "phi/sources.tsv" {
            return Err(vec![format!("unexpected path {path}")]);
        }
        if proposed.contains("title new") {
            Ok(())
        } else {
            Err(vec!["the block misses its title".to_string()])
        }
    }

    fn accepts_any(_path: &str, _current: &str, _proposed: &str) -> Result<(), Vec<String>> {
        Ok(())
    }

    #[test]
    fn repository_policy_covers_work_and_release_registers() {
        let p = repository_policy();
        assert!(!p.is_empty());
        assert!(p.contains("phi/sources.tsv"));
        assert!(p.contains("phi/measurements.φ"));
        assert!(p.contains("phi/documents.φ"));
        assert!(!p.contains("phi/x.φ"));
        assert!(!p.contains("src/gate/register_write.rs"));
    }

    #[test]
    fn empty_policy_refuses_every_register_path() {
        let p = RegisterPolicy::from_paths(Vec::<String>::new());
        assert!(!p.contains("phi/sources.tsv"));
        let args = r#"{"filePath":"phi/sources.tsv","newString":"x"}"#;
        assert!(direct_tool_violation_with(&p, "write", args).is_none());
        let gate = RegisterWriteGate::new(p, "/nonexistent", accepts_title);
        let err = gate.propose("phi/sources.tsv", "title new\n").unwrap_err();
        assert_eq!(err.rule, "register-write-unscoped");
    }

    #[test]
    fn direct_edit_and_write_of_register_are_refused() {
        let p = policy();
        for tool in ["edit", "write", "patch", "multiedit"] {
            let args = r#"{"filePath":"phi/sources.tsv","newString":"title new\n"}"#;
            let v = direct_tool_violation_with(&p, tool, args).unwrap();
            assert_eq!(v.rule, "register-write-direct");
            assert_eq!(v.detail.contains("phi/sources.tsv"), true);
        }
        let args = r#"{"path":"phi/sources.tsv","content":"title new\n"}"#;
        assert_eq!(
            direct_tool_violation_with(&p, "write", args).unwrap().rule,
            "register-write-direct"
        );
    }

    #[test]
    fn direct_write_path_spelling_cannot_evade() {
        let p = policy();
        for path in [
            "./phi/sources.tsv",
            "phi/./sources.tsv",
            "docs/../phi/sources.tsv",
            "/opt/omegaflow/phi/sources.tsv",
        ] {
            let args = format!(r#"{{"filePath":"{path}","newString":"title new\n"}}"#);
            let v = direct_tool_violation_with(&p, "write", &args).unwrap();
            assert_eq!(v.rule, "register-write-direct", "{path}");
        }
    }

    #[test]
    fn direct_write_without_path_is_refused() {
        let p = policy();
        assert_eq!(
            direct_tool_violation_with(&p, "write", r#"{"newString":"x"}"#)
                .unwrap()
                .rule,
            "register-write-unidentified"
        );
        assert_eq!(
            direct_tool_violation_with(&p, "edit", "not json")
                .unwrap()
                .rule,
            "register-write-unidentified"
        );
    }

    #[test]
    fn direct_write_outside_scope_is_left_to_existing_gates() {
        let p = policy();
        let args = r#"{"filePath":"docs/notes.md","newString":"text"}"#;
        assert!(direct_tool_violation_with(&p, "write", args).is_none());
        let args =
            r#"{"filePath":"phi/x.φ","newString":"field a a inverse-square em nT 4 0.0 0.0\n"}"#;
        assert!(direct_tool_violation_with(&p, "write", args).is_none());
    }

    #[test]
    fn invalid_block_changes_nothing() {
        let root = fixture("invalid");
        let gate = RegisterWriteGate::new(policy(), &root, accepts_title);
        let err = gate
            .propose("phi/sources.tsv", "title broken\n")
            .unwrap_err();
        assert_eq!(err.rule, "register-write-invalid-block");
        let unchanged = fs::read_to_string(root.join("phi/sources.tsv")).unwrap();
        assert_eq!(unchanged, "title old\n");
        let entries: Vec<_> = fs::read_dir(root.join("phi"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(entries, vec!["sources.tsv".to_string()]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn valid_write_replaces_atomically() {
        let root = fixture("valid");
        let gate = RegisterWriteGate::new(policy(), &root, accepts_title);
        let proposal = gate.propose("phi/sources.tsv", "title new\n").unwrap();
        assert_eq!(proposal.path(), "phi/sources.tsv");
        let receipt = gate.commit(proposal).unwrap();
        assert_eq!(receipt.path, "phi/sources.tsv");
        assert_eq!(receipt.bytes, "title new\n".len());
        let content = fs::read_to_string(root.join("phi/sources.tsv")).unwrap();
        assert_eq!(content, "title new\n");
        let entries: Vec<_> = fs::read_dir(root.join("phi"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(entries, vec!["sources.tsv".to_string()]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn base_moved_between_propose_and_commit_is_refused() {
        let root = fixture("moved");
        let gate = RegisterWriteGate::new(policy(), &root, accepts_title);
        let proposal = gate.propose("phi/sources.tsv", "title new\n").unwrap();
        fs::write(root.join("phi/sources.tsv"), "title external\n").unwrap();
        let err = gate.commit(proposal).unwrap_err();
        assert_eq!(err.rule, "register-write-base-moved");
        let content = fs::read_to_string(root.join("phi/sources.tsv")).unwrap();
        assert_eq!(content, "title external\n");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn unscoped_path_is_refused_by_the_gate() {
        let root = fixture("unscoped");
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::write(root.join("docs/notes.md"), "text\n").unwrap();
        let gate = RegisterWriteGate::new(policy(), &root, accepts_title);
        let err = gate.propose("docs/notes.md", "title new\n").unwrap_err();
        assert_eq!(err.rule, "register-write-unscoped");
        assert_eq!(
            fs::read_to_string(root.join("docs/notes.md")).unwrap(),
            "text\n"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_register_is_refused_without_creation() {
        let root = fixture("missing");
        let gate = RegisterWriteGate::new(
            RegisterPolicy::from_paths(["phi/absent.tsv"]),
            &root,
            accepts_any,
        );
        let err = gate.propose("phi/absent.tsv", "title new\n").unwrap_err();
        assert_eq!(err.rule, "register-write-target-absent");
        assert!(!root.join("phi/absent.tsv").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_register_target_is_refused() {
        use std::os::unix::fs::symlink;
        let root = fixture("symlink");
        let real = root.join("real.tsv");
        fs::write(&real, "title real\n").unwrap();
        symlink(&real, root.join("phi/sources.tsv")).unwrap();
        let gate = RegisterWriteGate::new(policy(), &root, accepts_title);
        let err = gate.propose("phi/sources.tsv", "title new\n").unwrap_err();
        assert_eq!(err.rule, "register-write-target-symlink");
        assert_eq!(fs::read_to_string(&real).unwrap(), "title real\n");
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn atomic_replace_keeps_the_register_mode() {
        use std::os::unix::fs::PermissionsExt;
        let root = fixture("mode");
        let target = root.join("phi/sources.tsv");
        fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();
        let gate = RegisterWriteGate::new(policy(), &root, accepts_title);
        let proposal = gate.propose("phi/sources.tsv", "title new\n").unwrap();
        gate.commit(proposal).unwrap();
        let mode = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640);
        let _ = fs::remove_dir_all(&root);
    }
}
