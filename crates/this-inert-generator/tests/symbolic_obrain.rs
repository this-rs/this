use std::{path::Path, process::Command};
use this_inert_generator::symbolic::{Claim, MathReceipt};

fn cli(bin: &Path, args: &[&str]) -> String {
    let output = Command::new(bin).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
#[ignore = "opt-in: requires a local Obrain executable, writes only a new temporary database"]
fn symbolic_certificate_survives_an_obrain_reopen() {
    let bin = std::path::PathBuf::from(std::env::var_os("THIS_SYMBOLIC_OBRAIN_BIN").unwrap());
    assert!(bin.is_absolute());
    let dir = std::env::temp_dir().join(format!(
        "this-symbolic-obrain-{}-{:x}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let db = dir.join("cert.obrain");
    let db = db.to_str().unwrap();
    let receipt = MathReceipt::generate(Claim::SymmetryAloneForcesCriticalLine).unwrap();
    let payload = serde_json::to_string(&receipt).unwrap();
    cli(&bin, &["init", db]);
    let encoded: String = payload.bytes().map(|b| format!("{b:02x}")).collect();
    let param = format!("receipt={encoded}");
    cli(
        &bin,
        &[
            "query",
            db,
            "CREATE (r:MathCertificate {key: 'symmetry-alone', receipt: $receipt}) RETURN r.key",
            "--format",
            "json",
            "-p",
            &param,
        ],
    );
    let json = cli(
        &bin,
        &[
            "query",
            db,
            "MATCH (r:MathCertificate {key: 'symmetry-alone'}) RETURN r.receipt",
            "--format",
            "json",
        ],
    );
    let rows: Vec<serde_json::Value> = serde_json::from_str(&json).unwrap();
    assert_eq!(rows.len(), 1);
    let text = rows[0]["r.receipt"].as_str().unwrap();
    let stored: String = serde_json::from_str(text).unwrap();
    assert_eq!(stored, encoded);
    let bytes: Vec<_> = (0..stored.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&stored[i..i + 2], 16).unwrap())
        .collect();
    assert_eq!(bytes, payload.as_bytes());
    let reopened: MathReceipt = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(reopened, receipt);
    assert!(reopened.verify());
}
