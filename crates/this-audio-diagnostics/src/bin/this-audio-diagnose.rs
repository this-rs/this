use std::{fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    for input in std::env::args_os().skip(1) {
        let path = PathBuf::from(input);
        let bytes = fs::read(&path)?;
        let a = this_audio_diagnostics::analyze_wav(&bytes)?;
        let mut output = path.as_os_str().to_os_string();
        output.push(".analysis.json");
        fs::write(PathBuf::from(output), a.json())?;
    }
    Ok(())
}
