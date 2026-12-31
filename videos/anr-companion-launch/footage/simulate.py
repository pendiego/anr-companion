"""Replaces the download and the PowerShell script of the install dialog with a short wait. Used by pc.sh, on the copy."""
import pathlib
import sys

path = pathlib.Path(sys.argv[1])
source = path.read_text()
start = source.index("        let task = cx.background_spawn(async move {")
end = source.index("        // Repaint the progress while the work runs.")
path.write_text(source[:start] + '''        // film: simulated
        let _ = (package, uninstall);
        let task = cx.spawn(async move |_, cx| {
            for step in 0..72u32 {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let t = step as f32 / 71.;
                progress.store((t * t * (3. - 2. * t) * 999.) as u32, Ordering::Relaxed);
            }
            progress.store(1000, Ordering::Relaxed);
            cx.background_executor().timer(Duration::from_millis(600)).await;
            let anr = exe_dir.join("anr");
            let _ = std::fs::create_dir_all(&anr);
            let ini = std::fs::read_to_string("tests/fixtures/anr.ini").unwrap_or_default();
            // Every feature off, so the film can switch them on.
            let ini = ini.replace("sr = 1", "sr = 0").replace("rr = 1", "rr = 0").replace("fg = 1", "fg = 0");
            let _ = std::fs::write(anr.join("anr.ini"), ini);
            Ok::<_, Error>("v0.2.0".to_string())
        });
''' + source[end:])
source = path.read_text()
shown = ".child(self.exe_dir.display().to_string())"
assert shown in source
# The games live inside the copy; show the path without it.
path.write_text(source.replace(shown, '.child(self.exe_dir.display().to_string().replace(concat!(env!("CARGO_MANIFEST_DIR"), "\\\\"), "C:\\\\").replace(\'/\', "\\\\"))'))
