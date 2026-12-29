//! Whole-program tests on a new, empty catalogue.
use crate::{advisor::builder::Query, core::Core, db::Db, hw::{self, sensors::Monitor}, load::{Kind, Plan}};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::atomic::{AtomicU32, Ordering}, time::Duration};

fn folder() -> PathBuf { static N: AtomicU32 = AtomicU32::new(0); let p = std::env::temp_dir().join(format!("pc-advisor-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))); std::fs::create_dir_all(&p).unwrap(); p }
fn pc(cpu: &str, gpu: &str, board: (&str, &str), sticks: Value, slots: u32, disk: (&str, &str), laptop: bool) -> Value {
    json!({"scannedAt": "2026-12-23T10:00:00Z", "host": "PC", "os": "Test", "laptop": laptop, "board": {"brand": board.0, "model": board.1}, "cpu": {"name": cpu}, "gpus": [{"name": gpu}], "ram": {"totalGB": 8, "usedPct": 50, "slots": slots, "sticks": sticks}, "systemDisk": {"model": "D", "media": disk.0, "bus": disk.1, "health": "Healthy"}, "systemVolume": {"letter": "C:", "sizeGB": 900, "freeGB": 600}})
}
fn stick(gb: u32, kind: &str) -> Value { json!({"gb": gb, "type": kind, "rated": 3200, "speed": 2666, "sodimm": false}) }
fn i5() -> Value { pc("Intel(R) Core(TM) i5-10400 CPU @ 2.90GHz", "Intel(R) UHD Graphics 630", ("ASUSTeK COMPUTER INC.", "PRIME H410M-E"), json!([stick(8, "DDR4")]), 2, ("HDD", "SATA"), false) }

fn bare() -> Core { Core::new(Db::open(&folder().join("t.db")).unwrap(), Monitor::start(|| {})).unwrap() }
/// The program comes without scores, so the tests use invented ones that only rise with the model number
fn core() -> Core {
    let c = bare();
    for (cat, name, key) in c.db.all("SELECT category, name, key FROM parts WHERE category IN ('cpu','gpu')", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))).unwrap() {
        let digits: f64 = key.split(|x: char| !x.is_ascii_digit()).filter(|d| d.len() >= 3).last().and_then(|d| d.parse().ok()).unwrap_or(0.0);
        let score = if cat == "cpu" { crate::advisor::names::parse_cpu(&key).map_or(5000.0, |i| 1500.0 * f64::from(i.tier) + 700.0 * f64::from(i.gen_) + f64::from(name.len() as u32)) } else if digits >= 1000.0 { (digits % 100.0) * 220.0 + (digits / 1000.0).floor() * 1100.0 } else { 900.0 };
        c.db.run("UPDATE parts SET score=?, score_source='measured' WHERE category=? AND name=?", (score, cat, name)).unwrap();
    }
    c
}
#[test]
fn works_without_scores_and_takes_them_from_a_file() {
    let c = bare();
    assert!(!c.has_scores("cpu") && !c.has_scores("gpu"));
    let id = c.store(&i5()).unwrap();
    let r = c.report(id, "gaming", true).unwrap();
    let kinds: Vec<&str> = r["advice"]["options"].as_array().unwrap().iter().map(|o| o["part"].as_str().unwrap()).collect();
    assert!(kinds.contains(&"ram") && kinds.contains(&"disk") && !kinds.contains(&"cpu") && r["pc"]["cpu"]["score"].is_null());
    import(&c, "csv", Some("category,name,score\ncpu,Intel Core i5-10400,100\ncpu,Intel Core i7-10700,150\n"), true);
    let r = c.report(id, "gaming", true).unwrap();
    assert_eq!(r["pc"]["cpu"]["score"], 100);
    assert!(names(&r["advice"]["options"]).contains(&"Intel Core i7-10700".to_string()));
}
fn names(v: &Value) -> Vec<String> { v.as_array().unwrap().iter().map(|o| o["name"].as_str().unwrap().into()).collect() }
fn import(c: &Core, id: &str, text: Option<&str>, accept: bool) -> Value {
    c.imports.start(id, text.map(Into::into), None, accept).unwrap();
    loop { let r = c.imports.runs().unwrap()[0].clone(); if r["state"] != "running" { std::thread::sleep(Duration::from_millis(30)); return r; } std::thread::sleep(Duration::from_millis(20)); }
}
fn query(show: &str, text: &str) -> Query { Query { show: show.into(), text: text.into(), sort: "value".into(), min_gain: 0.0, max_price: 0.0, page: 1 } }

#[test]
fn advice_never_changes_the_platform() {
    let c = core();
    for (scan, allowed) in [(i5(), "LGA1200 (10th gen)"), (pc("Intel(R) Core(TM) i5-8400 CPU", "NVIDIA GeForce GTX 1060 6GB", ("", "Z"), json!([stick(8, "DDR4"), stick(8, "DDR4")]), 4, ("SSD", "SATA"), false), "LGA1151 (300 series)"), (pc("AMD Ryzen 5 3600 6-Core Processor", "NVIDIA GeForce GTX 1660 SUPER", ("", ""), json!([stick(8, "DDR4")]), 4, ("SSD", "NVMe"), false), "AM4")] {
        let id = c.store(&scan).unwrap();
        for p in ["office", "dev", "gaming"] {
            let r = c.report(id, p, true).unwrap();
            let all = r["advice"]["options"].as_array().unwrap();
            for o in all.iter().filter(|o| o["part"] == "cpu") { assert_eq!(c.cat.get(o["partId"].as_i64().unwrap()).unwrap().unwrap().specs["platform"], allowed); }
            assert!(all.iter().all(|o| o["checks"].as_array().unwrap().iter().all(|c| c["status"] != "fail")));
            let plans = r["advice"]["plans"].as_array().unwrap();
            assert!(plans.len() > 1 || p != "gaming");
            assert!(plans.windows(2).all(|x| x[0]["cost"].as_f64() < x[1]["cost"].as_f64() && x[0]["value"].as_f64() < x[1]["value"].as_f64()));
        }
    }
}
#[test]
fn builder_marks_what_fits_and_what_does_not() {
    let c = core();
    let id = c.store(&i5()).unwrap();
    let good = c.browse(id, "gaming", "cpu", &[], &query("ok", "")).unwrap();
    assert!(good["total"].as_i64().unwrap() > 0 && good["items"].as_array().unwrap().iter().all(|i| i["verdict"] == "ok" && i["specs"]["socket"] == "LGA1200"));
    let bad = c.browse(id, "gaming", "cpu", &[], &query("bad", "ryzen")).unwrap();
    assert!(bad["items"].as_array().unwrap().iter().all(|i| i["verdict"] == "bad" && i["checks"].as_array().unwrap().iter().any(|c| c["status"] == "fail")));
    let r = c.build(id, "gaming", &[bad["items"][0]["id"].as_i64().unwrap()]).unwrap();
    assert_eq!((r["verdict"].as_str(), r["from"]["value"] == r["to"]["value"]), (Some("bad"), true)); // a part that does not fit adds nothing
    assert!(c.browse(id, "gaming", "nope", &[], &query("ok", "")).is_err() && c.build(id, "gaming", &[999_999]).is_err());
}
#[test]
fn corrections_and_prices() {
    let c = core();
    let id = c.store(&i5()).unwrap();
    for (k, v) in [("psuWatts", json!("550")), ("disk", json!("sata")), ("label", json!(" Desk "))] { c.correct(id, k, &v).unwrap(); }
    assert_eq!(c.report(id, "office", true).unwrap()["overrides"], json!({"psuWatts": 550, "disk": "sata", "label": "Desk"}));
    for (k, v) in [("psuWatts", json!("nan")), ("psuWatts", json!(9999)), ("cpuId", json!(99999)), ("evil", json!(1))] { assert!(c.correct(id, k, &v).is_err(), "{k}"); }
    c.correct(id, "psuWatts", &Value::Null).unwrap();
    assert_eq!(c.report(id, "office", true).unwrap()["overrides"], json!({"disk": "sata", "label": "Desk"}));
    assert!(c.store(&json!({"hello": 1})).is_err() && c.report(999, "office", true).is_err() && c.report(id, "x", true).is_err());
    let part = c.cat.search("gpu", "rtx 4060", "", 1, 1, false).unwrap().3[0].id;
    c.cat.set_price(part, &json!("21000")).unwrap();
    assert_eq!(c.part(&c.cat.get(part).unwrap().unwrap())["market"], json!({"amount": 21000, "kind": "own", "about": false, "used": false}));
}
#[test]
fn parts_and_csv() {
    let c = core();
    let id = c.store(&i5()).unwrap();
    let new = json!({"category": "gpu", "name": "GeForce RTX 6060", "score": "27000", "price": "30000", "recommend": true, "specs": {"vramGB": "12", "tdp": 150}});
    let part = c.cat.save(&new, None).unwrap();
    let has = || names(&c.report(id, "gaming", true).unwrap()["advice"]["options"]).contains(&"GeForce RTX 6060".to_string());
    assert!(has());
    let mut again = new; again["name"] = json!("NVIDIA RTX 6060");
    assert!(c.cat.save(&again, None).is_err() && c.cat.save(&json!({"category": "gpu", "name": "Y", "url": "javascript:1"}), None).is_err());
    c.cat.remove(part.id).unwrap();
    assert!(!has());
    let f = folder().join("p.csv");
    std::fs::write(&f, "category,name,price,totalGB,type\nram,\"Test, kit\",1500,16,DDR4\n").unwrap();
    c.open_file(&f).unwrap();
    while c.imports.runs().unwrap()[0]["state"] == "running" { std::thread::sleep(Duration::from_millis(20)); }
    assert_eq!(c.imports.runs().unwrap()[0]["added"], 1);
    std::thread::sleep(Duration::from_millis(50));
    assert!(import(&c, "csv", Some("category,name,score\nram,x,1\nnope,y,2\n"), true)["message"].as_str().unwrap().starts_with("Row 3: unknown category"));
    let scan = folder().join("scan.json");
    std::fs::write(&scan, i5().to_string()).unwrap();
    assert!(c.open_file(&scan).is_ok() && c.open_file(&folder().join("none.json")).is_err());
}
#[test]
fn opendb_download() {
    let rec = [("GPU/g1", json!({"chipset": "GeForce RTX 6070", "chipset_manufacturer": "NVIDIA", "memory": 16, "core_count": 7000, "core_boost_clock": 2700, "tdp": 240, "length": 290, "metadata": {"name": "Demo RTX 6070 Fan", "manufacturer": "Demo"}})),
        ("CPU/c1", json!({"socket": "AM4", "cores": {"total": 6, "threads": 12}, "clocks": {"performance": {"base": 3.6, "boost": 4.2}}, "specifications": {"tdp": 65}, "metadata": {"name": "AMD Ryzen 5 3600", "manufacturer": "AMD", "releaseYear": 2019}}))];
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(vec![], flate2::Compression::fast()));
    for (p, v) in rec.iter().map(|(p, v)| { let mut v = v.clone(); v["opendb_id"] = json!(p); (*p, v.to_string()) }).chain([("CPU/broken", "{".to_string())]) { let mut h = tar::Header::new_gnu(); h.set_size(v.len() as u64); h.set_cksum(); tar.append_data(&mut h, format!("repo-main/open-db/{p}.json"), v.as_bytes()).unwrap(); }
    let data = tar.into_inner().unwrap().finish().unwrap();
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    unsafe { std::env::set_var("OPENDB_URL", format!("http://{}", server.server_addr())); for k in ["HTTP_PROXY", "http_proxy", "HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"] { std::env::remove_var(k); } }
    std::thread::spawn(move || for q in server.incoming_requests() {
        let same = q.headers().iter().any(|h| h.field.equiv("If-None-Match") && h.value == "\"v1\"");
        let _ = q.respond(tiny_http::Response::from_data(if same { vec![] } else { data.clone() }).with_status_code(if same { 304 } else { 200 }).with_header(tiny_http::Header::from_bytes("ETag", "\"v1\"").unwrap()));
    });
    let c = core();
    assert!(c.imports.start("opendb", None, None, false).is_err()); // licence first
    let r = import(&c, "opendb", None, true);
    assert_eq!((r["state"].as_str(), r["added"].as_i64()), (Some("done"), Some(2)), "{r}"); // the card and its chip; the processor is merged
    let chip = c.cat.search("gpu", "6070", "", 1, 5, false).unwrap().3[0].json();
    assert_eq!((chip["status"].as_str(), chip["specs"]["tdp"].as_i64(), chip["specs"]["vramGB"].as_i64()), (Some("review"), Some(240), Some(16)));
    assert_eq!(import(&c, "opendb", None, false)["message"], "Already up to date");
}

#[test]
fn checks_use_stored_results() {
    let c = core();
    std::thread::sleep(Duration::from_millis(1600));
    let r = c.results().unwrap();
    let open = |r: &crate::core::Results, n: &str| r.checks.iter().find(|x| x.part == "Processor" && x.name == n).unwrap().state;
    assert_eq!(open(&r, "Load test"), crate::health::State::Unknown);
    assert!(c.load_test(Plan::new(Kind::Cpu, 2)) && !c.load_test(Plan::new(Kind::Cpu, 2)));
    while c.busy() { std::thread::sleep(Duration::from_millis(50)); }
    let r = c.results().unwrap();
    assert_eq!((open(&r, "Load test"), r.tests.len(), r.tests[0].2["errors"].as_u64()), (crate::health::State::Ok, 1, Some(0)));
    c.scan_once().unwrap(); c.scan_once().unwrap();
    assert_eq!(c.scans().unwrap().len(), 1); // the same PC is stored once
}
#[test]
fn full_check_measures_tests_and_reports() {
    let c = core();
    std::thread::sleep(Duration::from_millis(1600));
    assert!(c.full_check(2, 200.0, false) && !c.full_check(2, 200.0, false));
    while c.busy() { std::thread::sleep(Duration::from_millis(50)); }
    assert_eq!(c.job().error, "");
    let r = c.results().unwrap();
    assert_eq!((r.speeds.len(), r.tests.len()), (1, 2));
    assert!(r.speeds[0].2["drive"]["readMBs"].as_f64().unwrap() > 0.0 && r.ratings.iter().any(|x| x.part == "Drives"));
    let f = c.save_report().unwrap();
    let t = std::fs::read_to_string(&f).unwrap();
    assert!(["== Processor: health ==", "== Speed ==", "== Load tests ==", "== CPU =="].iter().all(|k| t.contains(k)));
    std::fs::remove_file(f).unwrap();
}
#[test]
fn sensor_modules_come_from_the_archive() {
    let intel = hw::cpuid::detect().vendor == "GenuineIntel";
    let want: &[&str] = if intel { &["IntelMSR.bin", "IntelMCHBAR.bin", "SmbusI801.bin"] } else { &["AMDFamily17.bin", "SmbusPIIX4.bin"] };
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    for n in want.iter().chain(&["../../evil.exe", "Other.bin"]) { z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap(); std::io::Write::write_all(&mut z, b"signed").unwrap(); }
    let data = z.finish().unwrap().into_inner();
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.server_addr());
    for k in ["HTTP_PROXY", "http_proxy", "HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"] { unsafe { std::env::remove_var(k); } }
    let b = base.clone();
    std::thread::spawn(move || for q in server.incoming_requests() { let body = if q.url() == "/m.zip" { data.clone() } else { json!({"assets": [{"browser_download_url": format!("{b}/notes.txt")}, {"browser_download_url": format!("{b}/m.zip")}]}).to_string().into_bytes() }; let _ = q.respond(tiny_http::Response::from_data(body)); });
    assert_eq!(crate::core::get_modules(&base).unwrap(), want.len());
    let f = hw::data_folder().join("pawnio");
    assert_eq!(std::fs::read_dir(&f).unwrap().count(), want.len());
    let _ = std::fs::remove_dir_all(f);
}

// ---- a small made-up Linux system on disk ----
#[cfg(unix)]
fn linux(gpus: &[(&str, &str, &str)], drive: &str, layers: &[&str], sticks: bool, more: &[(&str, &str)]) -> PathBuf {
    let root = folder();
    let put = |p: &str, t: &str| { let p = root.join(p); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, format!("{t}\n")).unwrap(); };
    let link = |p: &str, to: &str| { let p = root.join(p); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::os::unix::fs::symlink(root.join(to), p).unwrap(); };
    put("proc/meminfo", "MemTotal:       16000000 kB\nMemFree: 1 kB\nMemAvailable:    8000000 kB");
    put("etc/os-release", "NAME=\"Ubuntu\"\nPRETTY_NAME=\"Ubuntu 24.04.3 LTS\"");
    for (k, v) in [("chassis_type", "3"), ("board_vendor", "ASUSTeK COMPUTER INC."), ("board_name", "PRIME H410M-E")] { put(&format!("sys/class/dmi/id/{k}"), v); }
    for (i, (v, d, r)) in gpus.iter().enumerate() { for (k, x) in [("class", "030000"), ("vendor", v), ("device", d), ("revision", r)] { put(&format!("sys/bus/pci/devices/0000:0{i}:00.0/{k}"), &format!("0x{x}")); } }
    if sticks { put("run/udev/data/+dmi:id", "E:MEMORY_ARRAY_NUM_DEVICES=2\nE:MEMORY_DEVICE_0_SIZE=8589934592\nE:MEMORY_DEVICE_0_TYPE=DDR4\nE:MEMORY_DEVICE_0_FORM_FACTOR=DIMM\nE:MEMORY_DEVICE_0_SPEED_MTS=3200\nE:MEMORY_DEVICE_0_CONFIGURED_SPEED_MTS=2666\nE:MEMORY_DEVICE_1_PRESENT=0"); }
    let (disk, part) = if drive == "nvme" { ("nvme0n1", "nvme0n1p2") } else { ("sda", "sda2") };
    let b = format!("sys/devices/{disk}");
    for (k, v) in [("queue/rotational", if drive == "hdd" { "1" } else { "0" }), ("device/model", "Demo Drive"), ("size", "1953525168")] { put(&format!("{b}/{k}"), v); }
    put(&format!("{b}/{part}/partition"), "2");
    link(&format!("sys/block/{disk}"), &b);
    let mut top = format!("{b}/{part}");
    for (i, _) in layers.iter().enumerate() { let dm = format!("sys/devices/virtual/dm-{i}"); link(&format!("{dm}/slaves/{}", top.rsplit('/').next().unwrap()), &top); top = dm; }
    link("sys/dev/block/259:2", &top);
    put("proc/self/mountinfo", &format!("25 1 259:2 / / rw,relatime shared:1 - ext4 /dev/{part} rw"));
    for (p, t) in more { put(p, t); }
    root
}
#[cfg(unix)]
#[test]
fn linux_scan() {
    let scan = |r: PathBuf| crate::advisor::scans::check(&hw::scan(&hw::linux::snapshot(&r).unwrap())).unwrap();
    let s = scan(linux(&[("8086", "9bc8", "03")], "nvme", &[], true, &[]));
    assert_eq!((s["os"].as_str(), s["board"]["model"].as_str(), s["gpus"][0]["name"].as_str()), (Some("Ubuntu 24.04.3 LTS"), Some("PRIME H410M-E"), Some("Intel UHD Graphics 630")));
    assert_eq!(s["ram"], json!({"totalGB": 15, "usedPct": 50, "slots": 2, "sticks": [{"gb": 8, "type": "DDR4", "rated": 3200, "speed": 2666, "sodimm": false}]}));
    assert_eq!((s["systemDisk"]["bus"].as_str(), s["systemDisk"]["media"].as_str(), s["systemDisk"]["sizeGB"].as_i64()), (Some("NVMe"), Some("SSD"), Some(932)));
    assert_eq!(scan(linux(&[], "hdd", &["crypt", "lvm"], true, &[]))["systemDisk"]["media"], "HDD");
    let s = scan(linux(&[("1002", "73ff", "c1"), ("1a03", "2000", "41")], "ssd", &[], false, &[]));
    assert_eq!((names(&s["gpus"]), s["notes"][0].as_str().unwrap().contains("systemd 248") || s["notes"][1].as_str().unwrap().contains("systemd 248")), (vec!["AMD Radeon RX 6600".to_string()], true));
    let s = scan(linux(&[("1002", "73ff", "c1")], "ssd", &[], true, &[("usr/share/libdrm/amdgpu.ids", "1.0.0\n73FF,\tC1,\tAMD Radeon RX 6600 XT")]));
    assert_eq!((names(&s["gpus"]), s["notes"].as_array().unwrap().len()), (vec!["AMD Radeon RX 6600 XT".to_string()], 0));
}
#[cfg(unix)]
#[test]
fn hardware_pages_hold_everything() {
    let scan = hw::tests::desktop(&linux(&[("8086", "9bc8", "03"), ("10de", "2489", "a1")], "hdd", &[], true, &[]));
    if let Ok(f) = std::env::var("DEMO_SCAN") { std::fs::write(f, scan.to_string()).unwrap(); }
    let c = core();
    let sheet = c.hardware(c.store(&scan).unwrap()).unwrap();
    let f = hw::flat(&sheet);
    for (k, v) in [("cpu/Code name", "Comet Lake"), ("cpu/Socket", "LGA1200"), ("cpu/Process", "14 nm"), ("cpu/Power (TDP)", "65 W"), ("board/Model", "PRIME H410M-E"), ("board/Chipset", "Intel H410"), ("board/Version", "1620"), ("board/Start mode", "UEFI"), ("memory/Type", "DDR4"), ("memory/Channel mode", "Single channel"), ("memory/DRAM frequency", "1333 MHz (2666 MT/s)"),
        ("memory/CAS latency (CL)", "19"), ("memory/Slots", "1 of 2 in use"), ("spd/Manufacturer", "Kingston"), ("spd/Rated speed", "3200 MT/s, PC4-25600 (25600 MB/s)"), ("spd/Made", "Week 14, 2021"), ("gpu/Chip", "GA104"), ("gpu/Process", "Samsung 8 nm"), ("gpu/Memory bus", "256 bit")] { assert_eq!(f.get(k).map(String::as_str), Some(v), "{k}"); }
    let xmp = &sheet["tabs"][4]["sections"][0]["table"]["rows"][1];
    assert_eq!((xmp[0].as_str(), xmp[1].as_str(), xmp[3].as_str(), xmp[6].as_str()), (Some("XMP 1"), Some("3200 MT/s"), Some("16-18-18-36"), Some("1.35 V")));
    assert!(hw::report(&sheet).contains("== Mainboard =="));
}
#[test]
fn uploaded_pages_are_cut_to_the_known_shape() {
    let mut s = i5();
    s["hw"] = json!({"tabs": [{"id": "cpu", "label": "L", "evil": {"a": 1}, "sections": [{"title": "T", "rows": [["a", {"x": 1}, 3]], "script": "x"}]}], "machine": 5});
    let c = crate::advisor::scans::check(&s).unwrap();
    assert_eq!(c["hw"], json!({"tabs": [{"id": "cpu", "label": "L", "sections": [{"title": "T", "rows": [["a", "{\"x\":1}", "3"]]}], "notes": []}], "access": "", "machine": "5"}));
}

#[test]
fn motherboard_support() {
    let c = core();
    let id = c.store(&i5()).unwrap();
    let v = c.board(id, "").unwrap();
    assert_eq!((v["chipset"].as_str(), v["socket"].as_str(), v["gens"].as_array().unwrap().len()), (Some("Intel H410"), Some("LGA1200"), 1));
    let cpu = |v: &Value, n: &str| v["cpus"].as_array().unwrap().iter().find(|x| x["name"].as_str().unwrap().ends_with(n)).map(|x| (x["state"].as_str().unwrap().to_string(), x["yours"] == true));
    assert_eq!((cpu(&v, "i5-10400"), cpu(&v, "i5-11400"), cpu(&v, "Ryzen 5 3600")), (Some(("ok".into(), true)), Some(("bad".into(), false)), None));
    let row = |v: &Value, k: &str, l: &str| v[k].as_array().unwrap().iter().find(|r| r[0] == l).map(|r| r[1].as_str().unwrap().to_string()).unwrap_or_default();
    assert_eq!((row(&v, "ram", "Slots").as_str(), row(&v, "ram", "Most memory").as_str()), ("2, 1 in use, 1 free", "64 GB, up to 32 GB per stick"));
    assert!(v["tips"][0].as_str().unwrap().contains("add one more 8 GB DDR4 stick") && !v["kits"].as_array().unwrap().is_empty() && v["kits"].as_array().unwrap().iter().all(|k| k["name"].as_str().unwrap().contains("DDR4") && !k["name"].as_str().unwrap().contains("laptop")));
    // The builder now knows the limit from the chipset
    let r = c.browse(id, "gaming", "ram", &[], &query("ok", "DDR4")).unwrap();
    assert!(r["total"].as_i64().unwrap() > 0);
    let b = c.board(id, "b550 tomahawk").unwrap();
    assert_eq!((b["socket"].as_str(), cpu(&b, "Ryzen 5 2600").map(|x| x.0), cpu(&b, "Ryzen 5 3600").map(|x| x.0)), (Some("AM4"), Some("bad".into()), Some("ok".into())));
    assert!(c.board(id, "xyz").is_err());
    let mut lap = i5(); lap["laptop"] = json!(true);
    let l = c.board(c.store(&lap).unwrap(), "").unwrap();
    assert!(l["mobile"] == true && l["cpus"].as_array().unwrap().is_empty());
}
