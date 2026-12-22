//! The built-in "dil.download" task over rdil-net's fake server (DIL's net_fake_backend):
//! /resume/changed drops after 8 bytes with an ETag, then honours If-Range -- the first run
//! keeps the .part and its validator and answers Retry, the second resumes with Range and
//! puts the whole file in place. No network, no scheduler: the task is run in-process, as
//! the platform's runner runs it.

use rdil_work::{DownloadState, Result, download_status, run};

#[test]
fn a_stopped_download_resumes_where_it_left_off() {
    rdil_net::fake::install();
    let dir = std::env::temp_dir().join(format!("rdil-work-dl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    rdil_work::testing::set_files_dir(&dir.to_string_lossy());
    let path = dir.join("file.bin").to_string_lossy().into_owned();
    let id = rdil_work::testing::APP_BASE + 7;
    let data = rdil_work::testing::job_data(id, "https://fake.example/resume/changed", &path);
    assert_eq!(run("dil.download", &data, None), Result::Retry);
    let s = download_status(id);
    assert_eq!(s.state, DownloadState::Paused, "{s:?}");
    assert_eq!(std::fs::read(format!("{path}.part")).unwrap(), b"01234567");
    assert_eq!(std::fs::read_to_string(format!("{path}.part.meta")).unwrap(), "\"v2\"");
    assert_eq!(run("dil.download", &data, None), Result::Success);
    assert_eq!(std::fs::read(&path).unwrap(), b"0123456789ABCDEFGHIJ");
    let s = download_status(id);
    assert_eq!((s.state, s.received, s.total), (DownloadState::Done, 20, 20));
    assert!(!std::path::Path::new(&format!("{path}.part.meta")).exists());
    let _ = std::fs::remove_dir_all(&dir);
}
