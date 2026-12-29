use super::SchedulerError;
use std::{io, path::Path};

const MIB: u64 = 1024 * 1024;

struct Volume {
    id: String,
    available: u64,
}

pub(super) fn preflight(work: &Path, output: &Path, video: bool) -> Result<(), SchedulerError> {
    let probe = |role, path: &Path| {
        volume(path).inspect_err(|error| {
            eprintln!("disk space unavailable for {role}: {}", error.kind());
        })
    };
    let work = probe("workspace", work);
    let output = probe("output", output);
    if let Some((role, available, required)) = shortage(work, output, video) {
        eprintln!(
            "insufficient disk space for {role}: {available} bytes available, {required} required"
        );
        return Err(io::Error::new(io::ErrorKind::StorageFull, "insufficient disk space").into());
    }
    Ok(())
}

fn shortage(
    work: io::Result<Volume>,
    output: io::Result<Volume>,
    video: bool,
) -> Option<(&'static str, u64, u64)> {
    let (work, output) = (work.ok()?, output.ok()?);
    let share = if video { 128 * MIB } else { 8 * MIB };
    if work.id == output.id {
        let available = work.available.min(output.available);
        return (available < 2 * share).then_some(("workspace and output", available, 2 * share));
    }
    [("workspace", work), ("output", output)]
        .into_iter()
        .find(|(_, volume)| volume.available < share)
        .map(|(role, volume)| (role, volume.available, share))
}

fn volume(path: &Path) -> io::Result<Volume> {
    for ancestor in path.ancestors() {
        if ancestor.try_exists()? {
            return probe_volume(ancestor);
        }
    }
    Err(io::ErrorKind::NotFound.into())
}

#[cfg(unix)]
fn probe_volume(path: &Path) -> io::Result<Volume> {
    use std::os::unix::fs::MetadataExt;
    Ok(Volume {
        id: path.metadata()?.dev().to_string(),
        available: fs2::available_space(path)?,
    })
}

#[cfg(windows)]
fn probe_volume(path: &Path) -> io::Result<Volume> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetVolumeNameForVolumeMountPointW, GetVolumePathNameW,
    };
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut mount = vec![0u16; path.len() + 2];
    let mut guid = [0u16; 64];
    let mut available = 0;
    unsafe {
        if GetVolumePathNameW(path.as_ptr(), mount.as_mut_ptr(), mount.len() as u32) == 0
            || GetVolumeNameForVolumeMountPointW(
                mount.as_ptr(),
                guid.as_mut_ptr(),
                guid.len() as u32,
            ) == 0
            || GetDiskFreeSpaceExW(
                path.as_ptr(),
                &mut available,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(Volume {
        id: String::from_utf16_lossy(&guid),
        available,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn space(id: &str, mib: u64) -> io::Result<Volume> {
        Ok(Volume {
            id: id.into(),
            available: mib * MIB,
        })
    }

    #[test]
    fn missing_output_uses_existing_ancestor_without_creating_it() {
        let root = tempfile::tempdir().unwrap();
        let work = root.path().canonicalize().unwrap();
        let output = work.join("new/subdir");
        assert_eq!(volume(&work).unwrap().id, volume(&output).unwrap().id);
        assert!(!output.exists());
    }

    #[test]
    fn shared_volume_sums_shares_and_separate_volumes_check_each_once() {
        assert!(shortage(space("a", 256), space("a", 256), true).is_none());
        assert!(shortage(space("a", 200), space("a", 200), true).is_some());
        assert!(shortage(space("a", 128), space("b", 128), true).is_none());
        assert_eq!(
            shortage(space("a", 127), space("b", 512), true).unwrap().0,
            "workspace"
        );
        assert_eq!(
            shortage(space("a", 512), space("b", 127), true).unwrap().0,
            "output"
        );
    }

    #[test]
    fn subtitles_for_large_input_need_only_the_fixed_floor() {
        assert!(shortage(space("a", 5120), space("a", 5120), false).is_none());
        assert!(shortage(space("a", 16), space("a", 16), false).is_none());
    }

    #[test]
    fn unknown_volume_space_never_blocks_execution() {
        assert!(shortage(
            Err(io::ErrorKind::PermissionDenied.into()),
            space("b", 0),
            true
        )
        .is_none());
        assert!(shortage(space("a", 0), Err(io::ErrorKind::NotFound.into()), false).is_none());
    }

    #[test]
    fn exhausted_volumes_block_subtitles_and_video() {
        assert!(shortage(space("a", 15), space("a", 15), false).is_some());
        assert!(shortage(space("a", 0), space("b", 512), true).is_some());
    }
}
