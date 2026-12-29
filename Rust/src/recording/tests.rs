use super::*;
use crate::{
    archive::{self, Archive, Progress},
    capture::{self, demo},
};
fn captures(temp: &Path, ext: &str) -> Vec<PathBuf> {
    let mut files = std::fs::read_dir(temp)
        .unwrap()
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|x| x == ext))
        .collect::<Vec<_>>();
    files.sort();
    files
}
#[test]
fn rotates_all_formats_and_builds_indexes() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = Recorder::start(
        dir.path(),
        1,
        [true, true, true],
        Policy {
            part_rows: 2,
            ..Default::default()
        },
    )
    .unwrap();
    let port = r.input();
    let data: Vec<_> = (0..7).map(demo).collect();
    for p in &data {
        assert!(port.send(p))
    }
    r.finish().unwrap();
    for ext in ["txt", "bin", "jsonl", "tdx"] {
        assert_eq!(captures(dir.path(), ext).len(), 4)
    }
    let paths = captures(dir.path(), "jsonl");
    let a = Archive::open(paths, &Progress::default()).unwrap();
    assert_eq!((a.cached, a.rows), (4, 7));
    assert_eq!(
        a.range(1, 5, &Progress::default()).unwrap()[2].data,
        data[3].data
    );
    assert_eq!(r.stats.snapshot()[0], 7);
    assert!(captures(dir.path(), "part").is_empty());
}
#[test]
fn elapsed_time_and_byte_rollover() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = Writer::new(
        dir.path(),
        1,
        [true, false, false],
        Policy {
            part_minutes: 1,
            part_mib: 1,
            ..Default::default()
        },
        Default::default(),
    )
    .unwrap();
    let p = Packet::new("Test", true, vec![0; 65535]);
    w.push(&p).unwrap();
    w.current.as_mut().unwrap().opened -= Duration::from_secs(61);
    w.push(&p).unwrap();
    assert_eq!(w.stats.part.load(Ordering::Relaxed), 2);
    for _ in 0..20 {
        w.push(&p).unwrap();
    }
    w.finish_part().unwrap();
    let files = captures(dir.path(), "jsonl");
    assert_eq!(files.len(), 3);
    assert!(files.iter().all(|f| f.metadata().unwrap().len() <= MIB));
    let a = Archive::open(files, &Progress::default()).unwrap();
    assert_eq!(a.rows, 22);
    assert_eq!(a.cached, 3);
}
#[test]
fn clean_quota_stop_keeps_complete_records() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = Recorder::start(
        dir.path(),
        1,
        [true, false, false],
        Policy {
            budget_mib: 1,
            ..Default::default()
        },
    )
    .unwrap();
    let p = Packet::new("D", false, vec![0; 65535]);
    for _ in 0..16 {
        let _ = r.input().send(&p);
    }
    let e = r.finish().unwrap_err();
    assert!(e.to_string().contains("上限"), "{e:#}");
    let files = captures(dir.path(), "jsonl");
    assert_eq!(files.len(), 1);
    assert!(files[0].metadata().unwrap().len() <= MIB);
    let data = capture::load(&files[0]).unwrap();
    assert!(!data.is_empty() && data.len() < 16);
    assert!(!captures(dir.path(), "tdx").is_empty());
    assert_eq!(r.stats.snapshot()[0], data.len() as u64);
    assert!(r.stats.snapshot()[3] > 0);
    assert!(captures(dir.path(), "part").is_empty());
}
#[test]
fn free_space_and_empty_output() {
    let dir = tempfile::tempdir().unwrap();
    let mut rec = Recorder::start(dir.path(), 1, [true, false, false], Policy::default()).unwrap();
    rec.finish().unwrap();
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    let mut w = Writer::new(
        dir.path(),
        2,
        [true, false, false],
        Policy::default(),
        Default::default(),
    )
    .unwrap();
    w.free_bytes = 1;
    assert!(w.push(&demo(1)).unwrap_err().to_string().contains("剩余"));
    w.finish_part().unwrap();
}

fn peak_mib() -> f64 {
    use windows_sys::Win32::System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::GetCurrentProcess,
    };
    unsafe {
        let mut counters = std::mem::zeroed::<PROCESS_MEMORY_COUNTERS>();
        let size = std::mem::size_of_val(&counters) as u32;
        assert_ne!(
            K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size),
            0
        );
        counters.PeakWorkingSetSize as f64 / MIB as f64
    }
}

#[test]
fn interrupted_writer_recovery() {
    const CHILD: &str = "TRACEDESK_TEST_WRITER_CHILD";
    if let Some(folder) = std::env::var_os(CHILD) {
        let mut writer = Writer::new(
            Path::new(&folder),
            1,
            [true, false, false],
            Policy {
                durable: true,
                ..Default::default()
            },
            Default::default(),
        )
        .unwrap();
        for i in 0..513 {
            writer.push(&demo(i)).unwrap();
        }
        writer.last_flush -= Duration::from_secs(1);
        writer.check_flush().unwrap();
        // Exit only the spawned test process, skipping Drop and normal part finalization.
        std::process::exit(73);
    }
    let dir = tempfile::tempdir().unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "recording::tests::interrupted_writer_recovery",
            "--test-threads=1",
        ])
        .env(CHILD, dir.path())
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(73));
    let files = captures(dir.path(), "part");
    assert_eq!(files.len(), 1);
    assert!(captures(dir.path(), "tdx").is_empty());
    let recovered = dir.path().join("recovered.jsonl");
    let p = Progress::default();
    assert_eq!(
        archive::recover(&files[0], &recovered, &p).unwrap(),
        (513, 0)
    );
    let source = Archive::open(vec![recovered], &p).unwrap();
    assert_eq!(source.rows, 513);
    assert_eq!(source.range(512, 1, &p).unwrap()[0].data, demo(512).data);
    assert!(files[0].exists());
}

// Run this test alone for a useful process peak. Backpressure here controls
// the synthetic producer only; the production acquisition path never blocks.
#[test]
#[ignore = "writes one million synthetic records and checks cold/warm disk indexes"]
fn million_record_workload() {
    const COUNT: usize = 1_000_000;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    assert!(available(dir).unwrap() > 768 * MIB);
    let mut recorder = Recorder::start(dir, 1, [true, false, false], Policy::default()).unwrap();
    let input = recorder.input();
    let mut p = Packet::new("TracePairTap12", false, vec![0u8; 64]);
    let start = p.time;
    let begin = Instant::now();
    for i in 0..COUNT {
        if i % 256 == 0 {
            while i as u64 > recorder.stats.saved.load(Ordering::Relaxed) + 4096 {
                assert!(!recorder.done());
                std::thread::yield_now()
            }
        }
        p.id = i as u64 + 1;
        p.rx = i % 2 == 1;
        p.time = start + chrono::Duration::microseconds(i as i64 * 100);
        p.data[..8].copy_from_slice(&p.id.to_le_bytes());
        if i == COUNT - 2 {
            p.data[8..16].copy_from_slice(b"ENDMARK!")
        }
        assert!(input.send(&p));
    }
    drop(input);
    recorder.finish().unwrap();
    let write_time = begin.elapsed();
    let [saved, bytes, parts, missed, index_errors] = recorder.stats.snapshot();
    assert_eq!((saved, missed, index_errors), (COUNT as u64, 0, 0));
    let paths = captures(dir, "jsonl");
    assert_eq!(parts, paths.len() as u64);
    let size: u64 = paths.iter().map(|p| p.metadata().unwrap().len()).sum();
    assert_eq!(size, bytes);
    let progress = Progress::default();
    let start_index = Instant::now();
    let warmed = Archive::open(paths.clone(), &progress).unwrap();
    let warm = start_index.elapsed();
    assert_eq!(warmed.cached, paths.len());
    assert_eq!(warmed.rows, COUNT);
    drop(warmed);
    let mut cache_bytes = 0;
    for path in &paths {
        let index = archive::sidecar(path);
        cache_bytes += index.metadata().unwrap().len();
        std::fs::remove_file(index).unwrap();
    }
    let timer = Instant::now();
    let source = Archive::open(paths, &progress).unwrap();
    let cold = timer.elapsed();
    assert_eq!(source.cached, 0);
    assert_eq!(source.rows, COUNT);
    let mut samples = vec![];
    for k in 0..500 {
        let n = (k * 99181) % COUNT;
        let timer = Instant::now();
        let page = source.range(n, archive::PAGE, &progress).unwrap();
        samples.push(timer.elapsed().as_secs_f64() * 1000.);
        assert_eq!(page[0].id, n as u64 + 1);
        assert_eq!(page.len(), archive::PAGE.min(COUNT - n));
        assert_eq!(page.last().unwrap().id, (n + page.len()) as u64);
    }
    samples.sort_by(f64::total_cmp);
    let timer = Instant::now();
    let matched = source.find(0, 2, "ENDMARK!", &progress).unwrap();
    let search = timer.elapsed();
    assert_eq!(matched, COUNT - 2);
    assert_eq!(
        source
            .seek_time(
                start.timestamp_micros() + 100 * (COUNT - 1) as i64,
                &progress
            )
            .unwrap(),
        COUNT - 1
    );
    let output = dir.join("rx.bin");
    let timer = Instant::now();
    let exported = source
        .export(&output, 4, 0..COUNT, 1, "", &progress)
        .unwrap();
    let export = timer.elapsed();
    assert_eq!(exported, COUNT / 2);
    assert_eq!(output.metadata().unwrap().len(), COUNT as u64 / 2 * 64);
    println!(
        "BENCHMARK {}",
        serde_json::json!({
            "rows":COUNT,"parts":parts,"jsonl_bytes":size,"index_bytes":cache_bytes,"payload_bytes":64,"writer_missed":missed,
            "write_ms":write_time.as_millis(),"records_per_second":(COUNT as f64/write_time.as_secs_f64()) as u64,
            "index_cached_ms":warm.as_secs_f64()*1000.,"index_rebuild_ms":cold.as_millis(),
            "read_page_ms_p50":samples[249],"read_page_ms_p95":samples[474],"read_page_ms_max":samples[499],
            "search_ms":search.as_millis(),"export_rx_ms":export.as_millis(),"exported_rx":exported,
            "peak_working_set_mib":peak_mib()
        })
    );
}
