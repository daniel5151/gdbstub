//! Tracepoints.

use crate::line;
use gdbstub_e2e::*;

fn config() -> Config {
    Config {
        guest: true,
        tracepoints: true,
        ..Default::default()
    }
}

/// Set a tracepoint, and collect something whenever it's hit.
fn trace(s: &mut Session, location: &str, collect: &str) {
    cmd!(s, "trace {location}");
    // same as `actions`, but that one only works interactively or in a script
    cmd!(s, "commands\ncollect {collect}\nend");
}

/// Trace the first two instructions of `bump`, and run until it has been called
/// three times. This results in six frames, alternating between the two.
fn collect(s: &mut Session) -> u32 {
    let bump = s.eval("&bump");
    trace(s, "*&bump", "$regs");
    trace(s, "*((char *)&bump + 4)", "$regs");
    let line = line("read-source");
    transcript!(
        s,
        "
        > break demo.c:{line}
        > tstart
        > continue
        Breakpoint 3, main
        > tstop
        @ trace_experiment_stop()
        "
    );
    bump
}

fn assert_frame(s: &mut Session, cmd: &str, frame: u32, bump: u32) {
    cmd!(s, "{cmd}").prints(&format!(
        "Found trace frame {frame}, tracepoint {}",
        frame % 2 + 1
    ));
    assert_eq!(s.eval("$trace_frame"), frame);
    assert_eq!(s.eval("$pc"), bump + 4 * (frame % 2));
    assert_eq!(s.eval("$r0"), frame / 2 + 1);
}

#[test]
fn start() {
    let mut s = Session::gdb(config());
    let bump = s.eval("&bump");
    trace(&mut s, "*&bump", "$regs");
    let reply = transcript!(
        s,
        r#"
        > tstart
        @ tracepoints_init()
        @ tracepoint_create_begin(1, {bump:#x}, enabled=true, step=0, pass=0)
        @ tracepoint_create_complete(1)
        @ tracepoint_attach_source(1, At, "*&bump")
        @ tracepoint_attach_source(1, Cmd, "collect $regs")
        @ trace_experiment_start()
        "#
    );
    assert!(
        reply
            .calls
            .iter()
            .any(|call| call.starts_with("tracepoint_create_continue(1, Registers("))
    );
    cmd!(s, "tstatus").prints("Trace is running on the target");
}

#[test]
fn status() {
    let mut s = Session::gdb(config());
    cmd!(s, "tstatus").prints("Collected 0 trace frames");
    collect(&mut s);
    transcript!(
        s,
        "
        > tstatus
        Trace stopped
        Collected 6 trace frames
        "
    );
}

#[test]
fn find_by_number() {
    let mut s = Session::gdb(config());
    let bump = collect(&mut s);
    let live = s.eval("$pc");
    assert_frame(&mut s, "tfind start", 0, bump);
    assert_frame(&mut s, "tfind", 1, bump);
    assert_frame(&mut s, "tfind 4", 4, bump);
    assert_frame(&mut s, "tfind 3", 3, bump);
    cmd!(s, "tfind end").calls(&["select_frame(Select(ffffffff))"]);
    assert_eq!(s.eval("$pc"), live);
}

#[test]
fn find_by_tracepoint() {
    let mut s = Session::gdb(config());
    let bump = collect(&mut s);
    assert_frame(&mut s, "tfind tracepoint 2", 1, bump);
    assert_frame(&mut s, "tfind tracepoint 2", 3, bump);
}

#[test]
fn find_by_pc() {
    let mut s = Session::gdb(config());
    let bump = collect(&mut s);
    assert_frame(&mut s, "tfind pc (char *)&bump + 4", 1, bump);
    assert_frame(&mut s, "tfind pc &bump", 2, bump);
}

#[test]
fn find_in_range() {
    let mut s = Session::gdb(config());
    let bump = collect(&mut s);
    assert_frame(
        &mut s,
        "tfind range (char *)&bump + 4, (char *)&bump + 8",
        1,
        bump,
    );
    assert_frame(&mut s, "tfind outside &bump, (char *)&bump + 2", 3, bump);
}

#[test]
fn find_nothing() {
    let mut s = Session::gdb(config());
    collect(&mut s);
    transcript!(
        s,
        "
        > tfind 6
        No trace frame found
        > p $trace_frame
        = -1
        "
    );
}

#[test]
fn disabled() {
    let mut s = Session::gdb(config());
    let reply = transcript!(
        s,
        "
        > trace bump
        > disable 1
        > trace main
        > tstart
        "
    );
    assert!(
        reply
            .calls
            .iter()
            .any(|call| call.contains("enabled=false"))
    );
    let line = line("read-source");
    transcript!(
        s,
        "
        > break demo.c:{line}
        > continue
        > tstatus
        Collected 1 trace frame
        "
    );
}

#[test]
fn pass_count() {
    let mut s = Session::gdb(config());
    let reply = transcript!(
        s,
        "
        > trace bump
        > passcount 2 1
        > tstart
        "
    );
    assert!(
        reply
            .calls
            .iter()
            .any(|call| call.ends_with("enabled=true, step=0, pass=2)"))
    );
}

#[test]
fn hit_counts() {
    let mut s = Session::gdb(config());
    collect(&mut s);
    let reply = transcript!(
        s,
        "
        > tstatus
        > info tracepoints
        "
    );
    assert_eq!(reply.output.matches("already hit 3 times").count(), 2);
}

#[test]
fn collect_expression() {
    let mut s = Session::gdb(config());
    trace(&mut s, "bump", "by + 1");
    let reply = cmd!(s, "tstart");
    assert!(
        reply
            .calls
            .iter()
            .any(|call| call.starts_with("tracepoint_create_continue(1, Expression("))
    );
}

#[test]
fn buffer_config() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > trace bump
        > set circular-trace-buffer on
        @ trace_buffer_configure(Shape(Circular))
        > set trace-buffer-size 4096
        @ trace_buffer_configure(Size(Some(4096)))
        > set trace-buffer-size unlimited
        @ trace_buffer_configure(Size(None))
        "
    );
}

#[test]
fn tsave() {
    let buffer: Vec<u8> = (0..5000u32).map(|i| (i + i / 256) as u8).collect();
    let mut s = Session::gdb(Config {
        trace_buffer: buffer.clone(),
        ..config()
    });
    let bump = s.eval("&bump");
    trace(&mut s, "*&bump", "$regs, by + 1");
    cmd!(s, "tstart");
    // `tsave` reads back both the tracepoints and the raw trace buffer
    let file = {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trace");
        cmd!(s, "tsave {}", path.display());
        std::fs::read(path).unwrap()
    };
    assert!(file.windows(buffer.len()).any(|w| w == buffer));
    let text = String::from_utf8_lossy(&file);
    // these are the definitions that gdbstub sends back to GDB
    for def in ["T1:{}:E:0:0", "A1:{}:R", "A1:{}:X", "Z1:{}:cmd:"] {
        let line = format!("\ntp {}", def.replace("{}", &format!("{bump:x}")));
        assert!(text.contains(&line), "no {line:?} in:\n{text}");
    }
}

/// After reconnecting, GDB has to ask the target what it's tracing.
#[test]
fn upload() {
    let mut s = Session::gdb(config());
    let bump = s.eval("&bump");
    trace(&mut s, "*&bump", "$regs, by + 1");
    transcript!(
        s,
        "
        > trace *&main
        > passcount 5
        > trace *((char *)&bump + 4)
        > disable 3

        > tstart
        > delete
        > info tracepoints
        No tracepoints
        "
    );
    s.reconnect();
    let second = bump + 4;
    transcript!(
        s,
        "
        > info tracepoints
        keep n   {second:#010x}
        pass count 5
        keep y   {bump:#010x}
        collect $regs, by + 1
        "
    );
}
