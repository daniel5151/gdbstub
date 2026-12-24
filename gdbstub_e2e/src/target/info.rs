//! Extensions that hand a fixed blob of data to the debugger, along with other
//! one-off extensions that don't warrant their own module.

use super::TestTarget;
use super::log_call;
use super::text;
use armv4t_emu::Memory;
use gdbstub::arch::RegId;
use gdbstub::arch::lldb::Encoding;
use gdbstub::arch::lldb::Format;
use gdbstub::arch::lldb::Generic;
use gdbstub::arch::lldb::Register;
use gdbstub::common::Endianness;
use gdbstub::common::Pid;
use gdbstub::outputln;
use gdbstub::target::TargetError;
use gdbstub::target::TargetResult;
use gdbstub::target::ext::auxv::Auxv;
use gdbstub::target::ext::exec_file::ExecFile;
use gdbstub::target::ext::flash::Flash;
use gdbstub::target::ext::host_info::HostInfo;
use gdbstub::target::ext::host_info::HostInfoResponse;
use gdbstub::target::ext::libraries::Libraries;
use gdbstub::target::ext::libraries::LibrariesSvr4;
use gdbstub::target::ext::lldb_register_info_override::Callback;
use gdbstub::target::ext::lldb_register_info_override::CallbackToken;
use gdbstub::target::ext::lldb_register_info_override::LldbRegisterInfoOverride;
use gdbstub::target::ext::memory_map::MemoryMap;
use gdbstub::target::ext::monitor_cmd::ConsoleOutput;
use gdbstub::target::ext::monitor_cmd::MonitorCmd;
use gdbstub::target::ext::process_info::ProcessInfo;
use gdbstub::target::ext::process_info::ProcessInfoResponse;
use gdbstub::target::ext::section_offsets::Offsets;
use gdbstub::target::ext::section_offsets::SectionOffsets;
use gdbstub::target::ext::target_description_xml_override::TargetDescriptionXmlOverride;
use gdbstub_arch::arm::reg::id::ArmCoreRegId;

const TRIPLE: &str = "armv4t-none-eabi";

/// Copy the requested part of `data` into `buf`, returning its length.
fn read(data: &[u8], offset: u64, length: usize, buf: &mut [u8]) -> usize {
    let data = data.get(offset as usize..).unwrap_or(&[]);
    let len = data.len().min(length).min(buf.len());
    buf[..len].copy_from_slice(&data[..len]);
    len
}

impl MemoryMap for TestTarget {
    fn memory_map_xml(&self, off: u64, len: usize, buf: &mut [u8]) -> TargetResult<usize, Self> {
        let xml = self.cfg.memory_map.unwrap_or_default();
        Ok(read(xml.as_bytes(), off, len, buf))
    }
}

impl ExecFile for TestTarget {
    fn get_exec_file(
        &self,
        _pid: Option<Pid>,
        off: u64,
        len: usize,
        buf: &mut [u8],
    ) -> TargetResult<usize, Self> {
        let path = self.cfg.exec_file.unwrap_or_default();
        Ok(read(path.as_bytes(), off, len, buf))
    }
}

impl Auxv for TestTarget {
    fn get_auxv(&self, off: u64, len: usize, buf: &mut [u8]) -> TargetResult<usize, Self> {
        Ok(read(
            self.cfg.auxv.as_deref().unwrap_or_default(),
            off,
            len,
            buf,
        ))
    }
}

impl Libraries for TestTarget {
    fn get_libraries(&self, off: u64, len: usize, buf: &mut [u8]) -> TargetResult<usize, Self> {
        let xml = self.cfg.libraries.unwrap_or_default();
        Ok(read(xml.as_bytes(), off, len, buf))
    }
}

impl LibrariesSvr4 for TestTarget {
    fn get_libraries_svr4(
        &self,
        off: u64,
        len: usize,
        buf: &mut [u8],
    ) -> TargetResult<usize, Self> {
        let xml = self.cfg.libraries_svr4.unwrap_or_default();
        Ok(read(xml.as_bytes(), off, len, buf))
    }
}

impl TargetDescriptionXmlOverride for TestTarget {
    fn target_description_xml(
        &self,
        annex: &[u8],
        off: u64,
        len: usize,
        buf: &mut [u8],
    ) -> TargetResult<usize, Self> {
        let (_, xml) = self
            .cfg
            .target_xml
            .iter()
            .flatten()
            .find(|(name, _)| name.as_bytes() == annex)
            .ok_or(TargetError::NonFatal)?;
        Ok(read(xml.as_bytes(), off, len, buf))
    }
}

impl SectionOffsets for TestTarget {
    fn get_section_offsets(&mut self) -> Result<Offsets<u32>, Self::Error> {
        self.cfg.section_offsets.map(|f| f()).ok_or("no offsets")
    }
}

impl LldbRegisterInfoOverride for TestTarget {
    fn lldb_register_info<'a>(
        &mut self,
        reg_id: usize,
        reg_info: Callback<'a>,
    ) -> Result<CallbackToken<'a>, Self::Error> {
        let Some((id, _)) = ArmCoreRegId::from_raw_id(reg_id) else {
            return Ok(reg_info.done());
        };
        let (name, generic) = match id {
            ArmCoreRegId::Sp => ("sp".into(), Some(Generic::Sp)),
            ArmCoreRegId::Lr => ("lr".into(), Some(Generic::Ra)),
            ArmCoreRegId::Pc => ("pc".into(), Some(Generic::Pc)),
            ArmCoreRegId::Cpsr => ("cpsr".into(), Some(Generic::Flags)),
            ArmCoreRegId::Fpr(i) => (format!("f{i}"), None),
            ArmCoreRegId::Fps => ("fps".into(), None),
            _ => (format!("r{reg_id}"), None),
        };
        // these have to match the layout of the `g` packet, where each of the
        // (legacy) FPA registers takes up 12 bytes
        let is_fpa = |id| matches!(id, 16..=23);
        let size = |id| if is_fpa(id) { 12 } else { 4 };
        Ok(reg_info.write(Register {
            name: &name,
            alt_name: None,
            bitsize: size(reg_id) * 8,
            offset: (0..reg_id).map(size).sum(),
            encoding: if is_fpa(reg_id) {
                Encoding::Vector
            } else {
                Encoding::Uint
            },
            format: if is_fpa(reg_id) {
                Format::VectorUInt8
            } else {
                Format::Hex
            },
            set: "Registers",
            gcc: None,
            dwarf: Some(reg_id),
            generic,
            container_regs: None,
            invalidate_regs: None,
        }))
    }
}

impl HostInfo for TestTarget {
    fn host_info(&self, f: &mut dyn FnMut(&HostInfoResponse<'_>)) -> Result<(), Self::Error> {
        f(&HostInfoResponse::Triple(TRIPLE));
        f(&HostInfoResponse::Endianness(Endianness::Little));
        f(&HostInfoResponse::PointerSize(4));
        Ok(())
    }
}

impl ProcessInfo for TestTarget {
    fn process_info(&self, f: &mut dyn FnMut(&ProcessInfoResponse<'_>)) -> Result<(), Self::Error> {
        f(&ProcessInfoResponse::Pid(Pid::MIN));
        f(&ProcessInfoResponse::Triple(TRIPLE));
        f(&ProcessInfoResponse::Endianness(Endianness::Little));
        f(&ProcessInfoResponse::PointerSize(4));
        Ok(())
    }
}

impl MonitorCmd for TestTarget {
    fn handle_monitor_cmd(
        &mut self,
        cmd: &[u8],
        mut out: ConsoleOutput<'_>,
    ) -> Result<(), Self::Error> {
        let cmd = text(cmd);
        log_call!(self, "handle_monitor_cmd({cmd})");
        outputln!(out, "you said: {cmd}");
        Ok(())
    }
}

impl Flash for TestTarget {
    fn flash_erase(&mut self, start: u32, length: u32) -> TargetResult<(), Self> {
        log_call!(self, "flash_erase({start:#x}, {length:#x})");
        for addr in start..start + length {
            self.machine.mem.w8(addr, 0xff);
        }
        Ok(())
    }

    fn flash_write(&mut self, start: u32, data: &[u8]) -> TargetResult<(), Self> {
        log_call!(self, "flash_write({start:#x}, len={:#x})", data.len());
        for (addr, byte) in (start..).zip(data) {
            self.machine.mem.w8(addr, *byte);
        }
        Ok(())
    }

    fn flash_done(&mut self) -> TargetResult<(), Self> {
        log_call!(self, "flash_done()");
        Ok(())
    }
}
