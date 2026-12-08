//! DXC, the DirectX Shader Compiler, for the window's and the HUD's DX12
//! shaders. Without it wgpu compiles them with FXC (`d3dcompiler_47.dll`),
//! which is slow on the HUD's shader: its two pipelines took 0.85 to 5.3 s on
//! an Intel Arc iGPU, against 0.24 to 0.84 s with DXC. Rune makes a new GPU
//! device, and so compiles them again, for the first dictation after five
//! idle minutes, and on that slow path the HUD often missed its first-frame
//! window and didn't show at all.
//!
//! A release build embeds `dxcompiler.dll` (build.rs, `HEX_DXC_DLL`) and
//! unpacks it into `%LOCALAPPDATA%\hex\dxc\<id>` before the GPU starts, then
//! names it to Rune by full path (`rune::set_dxc_path`). Nothing is loaded
//! from `PATH` or the current folder (#587, #589). DXC 1.10 signs the shaders
//! it compiles itself, so `dxil.dll` isn't needed. A build without
//! `HEX_DXC_DLL`, or an unpack that fails, leaves the choice to Rune: FXC,
//! unless a `dxcompiler.dll` sits beside `hex.exe`.

/// Before the app's GPU starts: unpacks the embedded `dxcompiler.dll` and
/// hands it to Rune. Logs what it did; a failure leaves Rune's own choice.
pub(crate) fn install() {
    #[cfg(hex_dxc)]
    match unpack() {
        Ok(dll) => {
            if rune::set_dxc_path(&dll) {
                tracing::info!(dll = %dll.display(), "DX12 shaders compile with DXC");
            } else {
                tracing::warn!("Rune chose its shader compiler before Hex named DXC");
            }
        }
        Err(error) => {
            tracing::warn!(%error, "couldn't unpack DXC; Rune picks the DX12 shader compiler")
        }
    }
}

#[cfg(hex_dxc)]
const DLL: &[u8] = include_bytes!(env!("HEX_DXC_DLL_PATH"));

/// The embedded DLL's content hash, so a new DXC gets its own folder and never
/// overwrites a file a running older Hex has loaded. Folders older builds
/// unpacked are left in place: one may belong to a Hex that is still running
/// and hasn't loaded its DLL yet, and a new folder only comes with a new DXC.
#[cfg(hex_dxc)]
const ID: &str = env!("HEX_DXC_ID");

#[cfg(hex_dxc)]
fn unpack() -> std::io::Result<std::path::PathBuf> {
    let root = crate::app_paths::dxc_dir().map_err(std::io::Error::other)?;
    write_once(&root.join(ID), DLL)
}

/// `dxcompiler.dll` in `dir` holding exactly `bytes`: kept when it already
/// does, otherwise written through a temporary file and a rename, so a crash
/// or a second Hex never leaves a partial DLL under the real name. wgpu
/// doesn't fall back to FXC from a DLL it can't load, so a damaged one must
/// never be handed to Rune.
#[cfg_attr(not(hex_dxc), allow(dead_code))]
fn write_once(dir: &std::path::Path, bytes: &[u8]) -> std::io::Result<std::path::PathBuf> {
    let dll = dir.join(DXC_DLL);
    let holds = |path: &std::path::Path| {
        std::fs::metadata(path).is_ok_and(|meta| meta.len() == bytes.len() as u64)
            && std::fs::read(path).is_ok_and(|found| found == bytes)
    };
    if holds(&dll) {
        return Ok(dll);
    }
    std::fs::create_dir_all(dir)?;
    let partial = dir.join(format!("{DXC_DLL}.{}.partial", std::process::id()));
    std::fs::write(&partial, bytes)?;
    let renamed = std::fs::rename(&partial, &dll);
    let _ = std::fs::remove_file(&partial);
    match renamed {
        Ok(()) => Ok(dll),
        // Another Hex put the same DLL there first and may have it loaded.
        Err(_) if holds(&dll) => Ok(dll),
        Err(error) => Err(error),
    }
}
/// The file name Rune and wgpu load DXC by.
const DXC_DLL: &str = "dxcompiler.dll";

#[cfg(test)]
mod tests {
    use super::write_once;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("hex-dxc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn unpacks_once_and_keeps_a_complete_dll() {
        let dir = temp("once");
        let dll = write_once(&dir, b"dxc").unwrap();
        assert_eq!(std::fs::read(&dll).unwrap(), b"dxc");
        let modified = std::fs::metadata(&dll).unwrap().modified().unwrap();
        assert_eq!(write_once(&dir, b"dxc").unwrap(), dll);
        assert_eq!(
            std::fs::metadata(&dll).unwrap().modified().unwrap(),
            modified,
            "a complete DLL isn't written again"
        );
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|entry| entry.path() != dll)
            .collect();
        assert!(leftovers.is_empty(), "no partial file is left behind");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rewrites_a_truncated_dll() {
        let dir = temp("truncated");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("dxcompiler.dll"), b"dx").unwrap();
        let dll = write_once(&dir, b"dxc").unwrap();
        assert_eq!(std::fs::read(dll).unwrap(), b"dxc");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rewrites_a_damaged_dll_of_the_same_length() {
        let dir = temp("damaged");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("dxcompiler.dll"), b"dxz").unwrap();
        let dll = write_once(&dir, b"dxc").unwrap();
        assert_eq!(std::fs::read(dll).unwrap(), b"dxc");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
