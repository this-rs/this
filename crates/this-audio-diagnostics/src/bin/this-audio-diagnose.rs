use std::{fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut inputs = std::env::args_os().skip(1).peekable();
    if inputs.next_if(|x| x == "--phonation").is_some() {
        let usage = "expected --phonation clip.wav";
        let file = inputs.next().ok_or(usage)?;
        if inputs.next().is_some() {
            return Err(usage.into());
        }
        let track = this_audio_diagnostics::auditory::phonation::measure_wav(&fs::read(file)?)?;
        println!("{}", track.json());
        return Ok(());
    }
    if inputs.next_if(|x| x == "--playback").is_some() {
        let usage = "expected --playback source.wav output.wav";
        let source = inputs.next().ok_or(usage)?;
        let output = inputs.next().ok_or(usage)?;
        if inputs.next().is_some() {
            return Err(usage.into());
        }
        let comparison = this_audio_diagnostics::auditory::playback::compare_playback(
            &fs::read(source)?,
            &fs::read(output)?,
        )?;
        println!("{}", comparison.json());
        return Ok(());
    }
    let auditory = inputs.next_if(|x| x == "--auditory").is_some();
    for input in inputs {
        let path = PathBuf::from(input);
        let bytes = fs::read(&path)?;
        let a = this_audio_diagnostics::analyze_wav(&bytes)?;
        let write_report = |suffix: &str, json: String| {
            let mut output = path.as_os_str().to_os_string();
            output.push(suffix);
            fs::write(PathBuf::from(output), json)
        };
        write_report(".analysis.json", a.json())?;
        if auditory {
            let ear = this_audio_diagnostics::auditory::hear_wav(&bytes)?;
            write_report(".auditory.json", ear.json())?;
        }
    }
    Ok(())
}
