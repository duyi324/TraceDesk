use super::*;
use crate::capture::{demo, load, save, write_json};
use std::io::Write;

#[test]
fn reads_and_exports_across_volumes() {
    let root = tempfile::tempdir().unwrap();
    let paths: Vec<_> = ["session.jsonl", "session-0002.jsonl", "session-0003.jsonl"]
        .map(|name| root.path().join(name))
        .to_vec();
    let start = chrono::Local::now();
    for (i, path) in paths.iter().enumerate() {
        let mut w = BufWriter::new(File::create_new(path).unwrap());
        for j in 0..173 {
            let id = i * 173 + j;
            let mut p = demo(id as u32);
            p.id = id as u64;
            p.time = start + chrono::Duration::milliseconds(id as i64 * 2);
            if id == 13 {
                p.lost = 3
            }
            write_json(&mut w, &p).unwrap();
        }
        w.flush().unwrap();
    }
    let progress = Progress::default();
    let a = Archive::open(paths.iter().rev().cloned().collect(), &progress).unwrap();
    assert_eq!((a.rows, a.cached, a.unsaved), (519, 0, 0));
    let data = a.range(127, 300, &progress).unwrap();
    assert_eq!(data.len(), 300);
    assert!(data.iter().enumerate().all(|(i, p)| p.id == 127 + i as u64));
    assert_eq!(a.range(13, 1, &progress).unwrap()[0].lost, 3);
    assert_eq!(a.find(172, 1, "ok,temp", &progress).unwrap(), 173);
    assert_eq!(a.find(0, 2, "52454144", &progress).unwrap(), 0);
    assert_eq!(
        a.seek_time(start.timestamp_micros() + 425001, &progress)
            .unwrap(),
        213
    );
    assert!(
        a.seek_time(start.timestamp_micros() + 10_000_000, &progress)
            .is_err()
    );
    let cached = Archive::open(paths, &progress).unwrap();
    assert_eq!(cached.cached, 3);
    for k in 0..5 {
        let dest = root.path().join(format!("exports{k}.dat"));
        assert_eq!(
            cached
                .export(&dest, k, 171..180, 1, "TEMP", &progress)
                .unwrap(),
            5
        );
        assert!(dest.metadata().unwrap().len() > 0);
        if k == 0 {
            assert_eq!(load(&dest).unwrap()[0].id, 171)
        }
        if k == 4 {
            assert_eq!(
                std::fs::read(&dest).unwrap(),
                (171..180)
                    .step_by(2)
                    .flat_map(|i| demo(i).data)
                    .collect::<Vec<_>>()
            );
        }
        assert!(cached.export(&dest, k, 0..10, 0, "", &progress).is_err());
    }
}

#[test]
fn changed_files_and_invalid_indexes() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("input.jsonl");
    let data = [demo(1), demo(2)];
    save(&path, 0, data.iter()).unwrap();
    let p = Progress::default();
    let open = || Archive::open(vec![path.clone()], &p).unwrap();
    let a = open();
    assert_eq!(a.cached, 0);
    assert_eq!(open().cached, 1);
    save(&path, 0, data[..1].iter()).unwrap();
    assert!(a.range(0, 1, &p).is_err());
    let a = open();
    assert_eq!(a.rows, 1);
    assert_eq!(a.cached, 0);
    assert_eq!(open().cached, 1);
    let index = sidecar(&path);
    std::fs::write(&index, b"unrelated file").unwrap();
    assert_eq!(open().unsaved, 1);
    assert_eq!(std::fs::read(&index).unwrap(), b"unrelated file");
    std::fs::write(&index, MAGIC).unwrap();
    assert_eq!(open().unsaved, 0);
    assert_eq!(open().cached, 1);
}

#[test]
fn recovers_complete_records_non_destructively() {
    let temp = tempfile::tempdir().unwrap();
    let src = temp.path().join("unfinished.jsonl.part");
    let out = temp.path().join("repaired.jsonl");
    let mut raw = b"\xef\xbb\xbf".to_vec();
    write_json(&mut raw, &demo(1)).unwrap();
    raw.extend(b"{bad}\r\n");
    raw.extend(vec![b'-'; 3 * MAX_LINE as usize]);
    raw.push(b'\n');
    write_json(&mut raw, &demo(2)).unwrap();
    raw.extend(b"{\"Time\":\"2026");
    fs::write(&src, &raw).unwrap();
    let progress = Progress::default();
    assert_eq!(recover(&src, &out, &progress).unwrap(), (2, 3));
    assert_eq!(fs::read(&src).unwrap(), raw);
    assert!(recover(&src, &out, &progress).is_err());
    assert_eq!(load(&out).unwrap().len(), 2);
    let canceled = temp.path().join("canceled.jsonl");
    progress.cancel();
    assert!(recover(&src, &canceled, &progress).is_err());
    assert!(!canceled.exists());
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 2);
}
#[test]
fn bounded_lines_and_invalid_ranges() {
    assert!(read_line(&mut &vec![b'x'; MAX_LINE as usize + 1][..], &mut vec![]).is_err());
    let p = Progress::default();
    let archive = Archive::default();
    assert!(archive.range(usize::MAX, 5, &p).is_err());
    assert!(archive.range(0, 10001, &p).is_err());
    assert!(archive.range(0, 0, &p).is_err());
}
