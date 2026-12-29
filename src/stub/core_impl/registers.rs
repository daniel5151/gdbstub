//! Bulk register access (`g` / `G`).

use super::prelude::*;
use crate::arch::Arch;
use crate::protocol::commands::_g_upcase::G;
use crate::protocol::hex::MARK;
use crate::protocol::hex::decode_hex_buf;
use crate::protocol::hex::decode_marked_hex_buf;
use crate::target::ext::base::BaseOps;
use crate::target::ext::base::unavailable_registers::RegisterSet;

/// Error code (`EINVAL`) returned when a register doesn't exist or can't be
/// written.
///
/// Must not be an empty reply, which debuggers interpret as "packet
/// unsupported" and stop sending altogether.
pub(super) const BAD_REG: u8 = 22;

impl<T: Target, C: Connection> GdbStubImpl<T, C> {
    /// Handles `g`.
    pub(super) fn read_registers(
        &mut self,
        res: &mut ResponseWriter<'_, C>,
        target: &mut T,
        buf: &mut [u8],
    ) -> Result<(), Error<T::Error, C::Error>> {
        let size = target.arch().view_size();
        let (buf, rest) = (buf.split_at_mut_checked(size)).ok_or(Error::PacketBufferOverflow)?;
        buf.fill(0);
        let addrs = buf.as_ptr_range();
        let regs = (target.arch().view_registers(buf)).ok_or(Error::InvalidArch)?;

        if let Some(ops) = target.base_ops().unavailable_registers() {
            let mut unavailable =
                RegisterSet::new(addrs, rest).ok_or(Error::PacketBufferOverflow)?;
            ops.read_some_registers(regs, &mut unavailable, self.current_mem_tid)
                .handle_error()?;
            if unavailable.is_misused() {
                return Err(Error::InvalidRegisterSet);
            }
            for (i, byte) in buf.iter().enumerate() {
                match unavailable.contains_byte(i) {
                    true => res.write_str("xx"),
                    false => res.write_hex(*byte),
                }
            }
            return Ok(());
        }

        match target.base_ops() {
            BaseOps::SingleThread(ops) => ops.read_registers(regs),
            BaseOps::MultiThread(ops) => ops.read_registers(regs, self.current_mem_tid),
        }
        .handle_error()?;
        res.write_hex_buf(buf);
        Ok(())
    }

    /// Handles `G`.
    // `contains` pulls in `memchr`, which is optimized for speed, not size
    #[allow(clippy::manual_contains)]
    pub(super) fn write_registers(
        &mut self,
        target: &mut T,
        cmd: G<'_>,
    ) -> Result<(), Error<T::Error, C::Error>> {
        if target.base_ops().unavailable_registers().is_some()
            && cmd.vals.body().iter().any(|c| *c == b'x')
        {
            return self.write_some_registers(target, cmd);
        }

        // Non-hex bytes here mean the client omitted some registers (`xx`).
        // That's allowed by the protocol, so return a non-fatal error rather
        // than aborting the session.
        let buf =
            decode_hex_buf(cmd.vals.into_body()).map_err(|_| Error::NonFatalError(BAD_REG))?;
        if buf.len() != target.arch().view_size() {
            return Err(Error::UnexpectedReg);
        }
        let regs = (target.arch().view_registers(buf)).ok_or(Error::InvalidArch)?;
        match target.base_ops() {
            BaseOps::SingleThread(ops) => ops.write_registers(regs),
            BaseOps::MultiThread(ops) => ops.write_registers(regs, self.current_mem_tid),
        }
        .handle_error()
    }

    /// Handles `G` when the client omitted one or more registers (`xx`).
    // DEVNOTE: `xx` bytes must be replaced with digits before hex decoding,
    // which overwrites the first half of the buffer where `xx` may appear.
    // Until decoding finishes, the entire buffer is occupied, leaving no room
    // for a separate bitmap.
    //
    // Because ASCII hex digits only use 7 bits, we stash each omitted-byte flag
    // in the high bit (`MARK`) of the corresponding byte in the second half of
    // the buffer (untouched during decoding), then pack those marks into a
    // `RegisterSet` in place:
    //
    // before:   |            hex digits             |
    // decoded:  |     values      |      marks      |
    // finally:  |     values      | set |           |
    fn write_some_registers(
        &mut self,
        target: &mut T,
        cmd: G<'_>,
    ) -> Result<(), Error<T::Error, C::Error>> {
        let size = target.arch().view_size();
        let (buf, body) = cmd.vals.into_raw_buf();
        if body.len() != size * 2 {
            return Err(Error::UnexpectedReg);
        }
        let buf = buf.get_mut(body.start..).ok_or(Error::UnexpectedReg)?;

        let mut pos = 0;
        for reg_size in register_sizes(target.arch(), size) {
            let end = pos + reg_size;
            let digits = (buf.get_mut(pos * 2..end * 2)).ok_or(Error::InvalidArch)?;
            if digits.iter().all(|c| c & !MARK == b'x') {
                digits.iter_mut().for_each(|c| *c = (*c & MARK) | b'0');
                let marks = buf.get_mut(size + pos..size + end);
                let marks = marks.ok_or(Error::InvalidArch)?;
                marks.iter_mut().for_each(|c| *c |= MARK);
            }
            pos = end;
        }

        decode_marked_hex_buf(buf, size).map_err(|_| Error::NonFatalError(BAD_REG))?;

        let (vals, marks) = buf.split_at_mut_checked(size).ok_or(Error::InvalidArch)?;
        let left_out =
            RegisterSet::from_marks(vals.as_ptr_range(), marks, MARK).ok_or(Error::InvalidArch)?;
        let regs = (target.arch().view_registers(vals)).ok_or(Error::InvalidArch)?;
        if let Some(ops) = target.base_ops().unavailable_registers() {
            ops.write_some_registers(regs, &left_out, self.current_mem_tid)
                .handle_error()?;
        }
        match left_out.is_misused() {
            true => Err(Error::InvalidRegisterSet),
            false => Ok(()),
        }
    }
}

/// Minimum packet buffer size required for bulk register access.
///
/// Without `SingleRegisterAccess`, debuggers must use `G` to write registers.
/// Pass `bulk_write = true` to reserve space for `G` unconditionally.
pub(crate) fn required_packet_buffer_size<T: Target>(target: &mut T, bulk_write: bool) -> usize {
    let bulk_write = bulk_write || target.base_ops().single_register_access().is_none();
    let size = target.arch().view_size();
    let mut read = size;
    if target.base_ops().unavailable_registers().is_some() {
        read += RegisterSet::required_space(size);
    }
    match bulk_write {
        true => read.max("$G#00".len() + size * 2),
        false => read,
    }
}

/// Iterate over the byte sizes of all non-on-demand registers (totalling
/// `total` bytes).
// DEVNOTE: avoids `describe_registers` so register name strings aren't pulled
// into the binary.
fn register_sizes(arch: &impl Arch, total: usize) -> impl Iterator<Item = usize> {
    let mut nums = 0..=u16::MAX;
    let mut remaining = total;
    core::iter::from_fn(move || {
        // stop scanning once we've accounted for every bulk register byte
        if remaining == 0 {
            return None;
        }
        let size = nums.find_map(|num| arch.register_size(num))?;
        remaining = remaining.saturating_sub(size);
        Some(size)
    })
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;
    use crate::arch::Feature;
    use crate::arch::RegisterTable;
    use crate::arch::Regs;
    use crate::common::Signal;
    use crate::stub::GdbStubBuilder;
    use crate::stub::GdbStubError;
    use crate::stub::state_machine::GdbStubState;
    use crate::target::TargetError;
    use crate::target::TargetResult;
    use crate::target::ext::base::single_register_access::Availability;
    use crate::target::ext::base::single_register_access::SingleRegisterAccess;
    use crate::target::ext::base::single_register_access::SingleRegisterAccessOps;
    use crate::target::ext::base::singlethread::SingleThreadBase;
    use crate::target::ext::base::singlethread::SingleThreadResume;
    use crate::target::ext::base::singlethread::SingleThreadResumeOps;
    use crate::target::ext::base::unavailable_registers::UnavailableRegisters;
    use crate::target::ext::base::unavailable_registers::UnavailableRegistersOps;
    use alloc::format;
    use alloc::string::String;
    use alloc::string::ToString;
    use alloc::vec;
    use alloc::vec::Vec;
    use core::convert::Infallible;
    use core::ops::Range;

    /// Registers 0 and 1 are 1 byte each, followed by a wider register and an
    /// on-demand register.
    struct TestArch {
        num: u16,
        size: u16,
    }

    impl Arch for TestArch {
        type Usize = u32;
        type Registers<'a> = &'a mut [u8];
        type Register<'a> = (u16, &'a mut [u8]);
        type BreakpointKind = usize;

        fn architecture(&self) -> Option<&str> {
            None
        }

        fn describe_registers(&self, table: &mut RegisterTable<'_>) {
            let (name, regs) = (
                "a",
                &[
                    Regs::new(0, "a b", 8),
                    Regs::new(self.num, "c", self.size * 8),
                ],
            );
            table.feature(&Feature { name, regs });
            let (name, regs) = ("b", &[Regs::new(self.num + 100, "d", 8)]);
            table.on_demand_feature(&Feature { name, regs });
        }

        fn view_registers<'a>(&self, buf: &'a mut [u8]) -> Option<&'a mut [u8]> {
            Some(buf)
        }

        fn view_register<'a>(&self, num: u16, buf: &'a mut [u8]) -> Option<(u16, &'a mut [u8])> {
            Some((num, buf))
        }
    }

    impl TestArch {
        /// Byte range of a bulk register, or `None` if on-demand / unknown.
        fn range(&self, num: u16) -> Option<Range<usize>> {
            match num {
                0 => Some(0..1),
                1 => Some(1..2),
                _ => (num == self.num).then_some(2..2 + usize::from(self.size)),
            }
        }
    }

    struct TestTarget {
        arch: TestArch,
        regs: Vec<u8>,
        /// `None` if this isn't supported.
        unavailable: Option<Vec<u16>>,
        single: bool,
    }

    impl TestTarget {
        fn new(unavailable: &[u16]) -> TestTarget {
            TestTarget {
                arch: TestArch { num: 10, size: 4 },
                regs: vec![0x10, 0x20, 0x30, 0x40, 0x50, 0x60],
                unavailable: Some(unavailable.into()),
                single: false,
            }
        }

        /// Responses to `packets`, or the first fatal error.
        fn run(&mut self, buf_len: usize, packets: &[&str]) -> Result<Vec<String>, String> {
            let mut buf = vec![0; buf_len];
            let builder = GdbStubBuilder::new(Output::default());
            self.run_stub(builder.with_packet_buffer(&mut buf), packets)
        }

        fn run_stub(
            &mut self,
            builder: GdbStubBuilder<'_, Self, Output>,
            packets: &[&str],
        ) -> Result<Vec<String>, String> {
            let err = |e: GdbStubError<Infallible, Infallible>| e.to_string();
            let stub = builder.build().unwrap();
            let (mut gdb, mut token) = stub.run_state_machine(self).map_err(err)?;
            let mut responses = vec![];
            for packet in packets {
                let sum = packet.bytes().fold(0u8, |a, b| a.wrapping_add(b));
                for byte in format!("${packet}#{sum:02x}").bytes() {
                    let GdbStubState::Idle(state) = gdb.state(token) else {
                        return Err("not idle".into());
                    };
                    token = state.incoming_data(self, byte).map_err(err)?;
                }
                let GdbStubState::Idle(mut state) = gdb.state(token) else {
                    return Err("not idle".into());
                };
                let out = core::mem::take(&mut state.borrow_conn().0);
                let out = String::from_utf8(out).unwrap();
                let out = out.trim_start_matches('+').strip_prefix('$').unwrap();
                responses.push(out.split_once('#').unwrap().0.to_string());
                token = state.into();
            }
            Ok(responses)
        }
    }

    #[derive(Default)]
    struct Output(Vec<u8>);

    impl Connection for Output {
        type Error = Infallible;

        fn write(&mut self, byte: u8) -> Result<(), Infallible> {
            self.0.push(byte);
            Ok(())
        }

        fn flush(&mut self) -> Result<(), Infallible> {
            Ok(())
        }
    }

    impl Target for TestTarget {
        type Arch = TestArch;
        type Error = Infallible;
        type Tid = ();

        fn arch(&self) -> &TestArch {
            &self.arch
        }

        fn base_ops(&mut self) -> BaseOps<'_, TestArch, Infallible, ()> {
            BaseOps::SingleThread(self)
        }

        fn guard_rail_implicit_sw_breakpoints(&self) -> bool {
            true
        }

        fn use_rle(&self) -> bool {
            false
        }
    }

    impl SingleThreadBase for TestTarget {
        fn read_registers(&mut self, regs: &mut [u8]) -> TargetResult<(), Self> {
            regs.copy_from_slice(&self.regs);
            Ok(())
        }

        fn write_registers(&mut self, regs: &mut [u8]) -> TargetResult<(), Self> {
            self.regs.copy_from_slice(regs);
            Ok(())
        }

        fn support_resume(&mut self) -> Option<SingleThreadResumeOps<'_, Self>> {
            Some(self)
        }

        fn support_single_register_access(&mut self) -> Option<SingleRegisterAccessOps<'_, Self>> {
            match self.single {
                true => Some(self),
                false => None,
            }
        }

        fn support_unavailable_registers(&mut self) -> Option<UnavailableRegistersOps<'_, Self>> {
            match self.unavailable {
                Some(_) => Some(self),
                None => None,
            }
        }

        fn read_addrs(&mut self, _start: u32, _data: &mut [u8]) -> TargetResult<usize, Self> {
            Err(TargetError::NonFatal)
        }

        fn write_addrs(&mut self, _start: u32, _data: &[u8]) -> TargetResult<(), Self> {
            Err(TargetError::NonFatal)
        }
    }

    impl SingleThreadResume for TestTarget {
        fn resume(&mut self, _signal: Option<Signal>) -> Result<(), Infallible> {
            Ok(())
        }
    }

    impl SingleRegisterAccess for TestTarget {
        fn read_register(
            &mut self,
            _tid: (),
            _reg: (u16, &mut [u8]),
        ) -> TargetResult<Availability, Self> {
            Ok(Availability::Unavailable)
        }

        fn write_register(&mut self, _tid: (), _reg: (u16, &mut [u8])) -> TargetResult<(), Self> {
            Err(TargetError::NonFatal)
        }
    }

    impl UnavailableRegisters for TestTarget {
        fn read_some_registers(
            &mut self,
            regs: &mut [u8],
            unavailable: &mut RegisterSet<'_>,
            _tid: (),
        ) -> TargetResult<(), Self> {
            for num in self.unavailable.iter().flatten() {
                match self.arch.range(*num) {
                    Some(range) => unavailable.insert(&regs[range]),
                    None => unavailable.insert(&[0u8; 1]),
                }
            }
            self.read_registers(regs)
        }

        fn write_some_registers(
            &mut self,
            regs: &mut [u8],
            left_out: &RegisterSet<'_>,
            _tid: (),
        ) -> TargetResult<(), Self> {
            let nums = [0, 1, self.arch.num];
            let mut all = true;
            for range in nums.into_iter().filter_map(|num| self.arch.range(num)) {
                match left_out.contains(&regs[range.clone()]) {
                    true => assert!(regs[range].iter().all(|b| *b == 0)),
                    false => {
                        self.regs[range.clone()].copy_from_slice(&regs[range]);
                        all = false;
                    }
                }
            }
            assert_eq!(left_out.contains(regs), all);
            Ok(())
        }
    }

    /// Packet buffer only needs to be as large as the incoming `G` packet.
    const EXACT: usize = "$G102030405060#00".len();

    /// See #204: omitted registers preserve their value, while explicit zeros
    /// overwrite them with zero.
    #[test]
    fn left_out() {
        for (unavailable, vals, expected) in [
            (
                vec![0],
                "xx2030405060",
                [0x99, 0x20, 0x30, 0x40, 0x50, 0x60],
            ),
            (
                vec![1],
                "10xx30405060",
                [0x10, 0x99, 0x30, 0x40, 0x50, 0x60],
            ),
            (
                vec![10],
                "1020xxxxxxxx",
                [0x10, 0x20, 0x99, 0x99, 0x99, 0x99],
            ),
            (
                vec![0, 10],
                "xx20xxxxxxxx",
                [0x99, 0x20, 0x99, 0x99, 0x99, 0x99],
            ),
            (vec![0, 1, 10], "xxxxxxxxxxxx", [0x99; 6]),
            (vec![], "102030405060", [0x10, 0x20, 0x30, 0x40, 0x50, 0x60]),
        ] {
            let mut target = TestTarget::new(&unavailable);
            assert_eq!(target.run(EXACT, &["g"]).unwrap(), [vals]);
            target.regs = vec![0x99; 6];
            let out = target.run(EXACT, &[&format!("G{vals}")]);
            assert_eq!(out.unwrap(), ["OK"], "{vals}");
            assert_eq!(target.regs, expected, "{vals}");
        }

        let mut target = TestTarget::new(&[]);
        let packets = ["Gxx0030405060", "g"];
        let out = target.run(EXACT, &packets).unwrap();
        assert_eq!(out, ["OK", "100030405060"]);
    }

    /// Malformed or unsupported partial writes leave all registers untouched.
    #[test]
    fn rejected() {
        let regs = "102030405060";
        for vals in ["xx20304050zz", "1x2030405060", "10203040xx60"] {
            let mut target = TestTarget::new(&[]);
            let packet = format!("G{vals}");
            assert_eq!(target.run(EXACT, &[&packet, "g"]).unwrap(), ["E16", regs]);
            target.unavailable = None;
            assert_eq!(target.run(EXACT, &[&packet, "g"]).unwrap(), ["E16", regs]);
        }
        let mut target = TestTarget::new(&[]);
        target.run(EXACT, &["Gxx20"]).unwrap_err();
    }

    /// Something that isn't in the buffer.
    #[test]
    fn misused_set() {
        let e = TestTarget::new(&[0, 5]).run(100, &["g"]).unwrap_err();
        assert!(
            e.contains("isn't a reference to one of the registers"),
            "{e}"
        );
    }

    /// `packet_buffer_size` acts as a hard cap even for heap-allocated buffers.
    #[test]
    fn heap_allocated_packet_buffer() {
        for (single, size) in [(false, EXACT), (true, 6 + 1)] {
            let mut target = TestTarget::new(&[0]);
            target.single = single;
            let builder = |size| GdbStubBuilder::new(Output::default()).packet_buffer_size(size);
            let e = target.run_stub(builder(size - 1), &["g"]).unwrap_err();
            assert!(e.contains(&format!("at least {size} bytes")), "{e}");
            let out = target.run_stub(builder(size), &["g"]).unwrap();
            assert_eq!(out, ["xx2030405060"]);
        }
    }

    /// Expedited registers included in a stop reply packet.
    #[test]
    fn expedited_registers() {
        fn report(regs: &mut [(u16, &mut [u8])]) -> Result<String, String> {
            let err = |e: GdbStubError<Infallible, Infallible>| e.to_string();
            let mut target = TestTarget::new(&[]);
            let mut buf = [0; 64];
            let builder = GdbStubBuilder::new(Output::default()).with_packet_buffer(&mut buf);
            let stub = builder.build().unwrap();
            let (mut gdb, mut token) = stub.run_state_machine(&mut target).map_err(err)?;
            for byte in b"$c#63" {
                let GdbStubState::Idle(state) = gdb.state(token) else {
                    return Err("not idle".into());
                };
                token = state.incoming_data(&mut target, *byte).map_err(err)?;
            }
            let GdbStubState::Running(mut state) = gdb.state(token) else {
                return Err("not running".into());
            };
            state.borrow_conn().0.clear();
            let mut reporter = state
                .report_stop(&mut target)
                .signal_with_thread(Signal::SIGTRAP, ())
                .map_err(err)?;
            for (num, val) in regs {
                reporter = reporter.add_reg((*num, val)).map_err(err)?;
            }
            token = reporter.done().map_err(err)?;
            let GdbStubState::Idle(mut state) = gdb.state(token) else {
                return Err("not idle".into());
            };
            Ok(String::from_utf8(core::mem::take(&mut state.borrow_conn().0)).unwrap())
        }

        let out = report(&mut [(1, &mut [0xab]), (10, &mut [1, 2, 3, 4])]).unwrap();
        assert!(out.contains(";01:ab;0a:01020304;#"), "{out}");
        // also possible for on-demand registers
        let out = report(&mut [(110, &mut [0xcd])]).unwrap();
        assert!(out.contains(";6e:cd;#"), "{out}");

        // wrong size, or no such register
        for (num, val) in [(1, &mut [0; 2][..]), (10, &mut [0; 1]), (5, &mut [0; 1])] {
            report(&mut [(num, val)]).unwrap_err();
        }
    }

    /// Without a target description, GDB may query registers that don't exist.
    #[test]
    fn nonexistent_register() {
        let mut target = TestTarget::new(&[]);
        target.single = true;
        let packets = ["p5", "P5=00", "p12345", "Pfffff=00"];
        let out = target.run(100, &packets).unwrap();
        assert_eq!(out, ["xx", "E16", "xx", "E16"]);
    }

    /// The error message includes how large the buffer has to be.
    #[test]
    fn packet_buffer_size() {
        #[track_caller]
        fn check(target: impl Fn() -> TestTarget, size: usize) {
            let packets = ["g", "G112233445566"];
            let expected = format!("at least {size} bytes");
            let e = target().run(size - 1, &packets[..1]).unwrap_err();
            assert!(e.contains(&expected), "{e}");
            let mut target = target();
            // debuggers don't write all registers if they don't have to
            let packets = if target.single {
                &packets[..1]
            } else {
                &packets
            };
            target.run(size, packets).unwrap();
        }
        let target = |single, unavailable| TestTarget {
            single,
            unavailable,
            ..TestTarget::new(&[])
        };
        check(|| target(false, None), EXACT);
        check(|| target(false, Some(vec![0, 10])), EXACT);
        check(|| target(true, None), 6);
        // it's about how many there are, and not about what's unavailable
        check(|| target(true, Some(vec![])), 6 + 1);
        check(|| target(true, Some(vec![10])), 6 + 1);

        let sparse = |single| TestTarget {
            arch: TestArch { num: 5000, size: 4 },
            ..target(single, Some(vec![5000]))
        };
        check(|| sparse(true), 6 + 1);
        check(|| sparse(false), EXACT);
        for single in [false, true] {
            let out = sparse(single).run(EXACT, &["G1020xxxxxxxx"]);
            assert_eq!(out.unwrap(), ["OK"]);
        }
    }

    /// Auto-sized buffers allocate enough space for the target's registers
    /// (including bulk `G` writes).
    #[test]
    fn auto_sized_packet_buffer() {
        for (reg_size, expected) in [(4, 0x1000), (5000, 0x4000)] {
            for single in [false, true] {
                let mut target = TestTarget::new(&[10]);
                target.arch.size = reg_size;
                target.regs = vec![0x10; 2 + usize::from(reg_size)];
                target.single = single;
                let builder = GdbStubBuilder::new(Output::default());
                let regs = "10".repeat(2) + &"xx".repeat(reg_size.into());
                let packets = ["qSupported:a+", "g", &format!("G{regs}")];
                let out = target.run_stub(builder, &packets).unwrap();
                let size = format!("PacketSize={expected:x};");
                assert!(out[0].starts_with(&size), "{}", out[0]);
                assert_eq!(out[1..], [&regs, "OK"]);
            }
        }
    }
}
