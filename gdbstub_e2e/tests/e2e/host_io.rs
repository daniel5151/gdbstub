//! Accessing files on the target.

use gdbstub_e2e::*;

fn config(files: Vec<(&'static str, Vec<u8>)>) -> Config {
    Config {
        files: Some(files),
        ..Default::default()
    }
}

/// Every byte value, and more than fits in one packet.
fn binary() -> Vec<u8> {
    (0..10_000u32).map(|i| (i + i / 256) as u8).collect()
}

fn demo_elf() -> Vec<u8> {
    std::fs::read(guest()).unwrap()
}

#[test]
fn get() {
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("file");
    let mut s = Session::gdb(config(vec![("/data", binary())]));
    transcript!(
        s,
        "
        > remote get /data {path}
        @ open(/data, 0x0, 0o0)
        @ close(fd=0)
        ",
        path = local.display()
    );
    assert_eq!(std::fs::read(local).unwrap(), binary());
}

#[test]
fn put() {
    let dir = tempfile::tempdir().unwrap();
    let (src, dst) = (dir.path().join("src"), dir.path().join("dst"));
    std::fs::write(&src, binary()).unwrap();
    let mut s = Session::gdb(config(vec![]));
    let reply = cmd!(s, "remote put {} /data", src.display());
    let writes = reply.calls.iter().filter(|c| c.starts_with("pwrite("));
    assert!(writes.count() > 1);
    cmd!(s, "remote get /data {}", dst.display());
    assert_eq!(std::fs::read(dst).unwrap(), binary());
}

#[test]
fn delete() {
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("file");
    let mut s = Session::gdb(config(vec![("/data", vec![1])]));
    let local = local.display();
    transcript!(
        s,
        "
        > remote delete /data
        @ unlink(/data)
        !> remote get /data {local}
        No such file or directory
        !> remote delete /data
        No such file or directory
        "
    );
}

#[test]
fn missing_file() {
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("file");
    let mut s = Session::gdb(config(vec![]));
    transcript!(
        s,
        "
        !> remote get /nope {path}
        No such file or directory
        @ open(/nope, 0x0, 0o0)
        ",
        path = local.display()
    );
}

#[test]
fn load_symbols() {
    let mut s = Session::gdb(Config {
        guest: true,
        symbols: false,
        ..config(vec![("/bin/app", demo_elf())])
    });
    transcript!(
        s,
        "
        !> p source
        No symbol table is loaded.
        > set sysroot target:
        > file target:/bin/app
        @ open(/bin/app, 0x0, 0o0)
        > p source
        = 7
        "
    );
}

/// GDB asks what the executable is, and fetches it from the target.
#[test]
fn exec_file() {
    let mut s = Session::launch(
        Client::Gdb,
        Config {
            guest: true,
            symbols: false,
            exec_file: Some("/bin/app"),
            ..config(vec![("/bin/app", demo_elf())])
        },
    );
    cmd!(s, "set sysroot target:");
    s.connect().calls(&["open(/bin/app, 0x0, 0o0)"]);
    cmd!(s, "p source").prints("= 7");
}

#[test]
fn info_proc_exe() {
    let mut s = Session::gdb(Config {
        exec_file: Some("/bin/app"),
        ..config(vec![])
    });
    transcript!(
        s,
        "
        > info proc exe
        exe = '/bin/app'
        @ readlink(/proc/1/exe)
        "
    );
}
