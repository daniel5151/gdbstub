//! Extensions that hand a fixed blob of data to the debugger, along with other
//! one-off extensions that don't warrant their own module.

use super::TestTarget;
use super::log_call;
use super::text;
use armv4t_emu::Memory;
use gdbstub::common::Endianness;
use gdbstub::common::Pid;
use gdbstub::common::xml::XmlCache;
use gdbstub::common::xml::XmlRequest;
use gdbstub::common::xml::XmlStorage;
use gdbstub::common::xml::XmlWriter;
use gdbstub::outputln;
use gdbstub::target::TargetError;
use gdbstub::target::TargetResult;
use gdbstub::target::ext::auxv::Auxv;
use gdbstub::target::ext::auxv::AuxvWriter;
use gdbstub::target::ext::exec_file::ExecFile;
use gdbstub::target::ext::exec_file::ExecFileWriter;
use gdbstub::target::ext::flash::Flash;
use gdbstub::target::ext::host_info::HostInfo;
use gdbstub::target::ext::host_info::HostInfoResponse;
use gdbstub::target::ext::libraries::Libraries;
use gdbstub::target::ext::libraries::LibrariesSvr4;
use gdbstub::target::ext::memory_map::MemoryMap;
use gdbstub::target::ext::monitor_cmd::ConsoleOutput;
use gdbstub::target::ext::monitor_cmd::MonitorCmd;
use gdbstub::target::ext::process_info::ProcessInfo;
use gdbstub::target::ext::process_info::ProcessInfoResponse;
use gdbstub::target::ext::section_offsets::Offsets;
use gdbstub::target::ext::section_offsets::SectionOffsets;

const TRIPLE: &str = "armv4t-none-eabi";

fn write_cached<S: XmlStorage>(
    xml: &mut XmlRequest<'_>,
    cache: Option<&mut XmlCache<S>>,
    write: fn(&mut XmlWriter<'_>),
) -> Result<(), S::Error> {
    let Some(cache) = cache else {
        write(xml.without_cache());
        return Ok(());
    };
    if let Some(mut xml) = xml.with_cache(cache)? {
        write(xml.as_mut());
        xml.finish();
    }
    Ok(())
}

impl MemoryMap for TestTarget {
    fn memory_map_xml(&mut self, xml: &mut XmlRequest<'_>) -> TargetResult<(), Self> {
        let write = self.cfg.memory_map.ok_or(TargetError::NonFatal)?;
        write_cached(xml, self.cfg.memory_map_cache.as_mut(), write)?;
        Ok(())
    }
}

impl ExecFile for TestTarget {
    fn get_exec_file(
        &mut self,
        _pid: Option<Pid>,
        path: &mut ExecFileWriter<'_>,
    ) -> TargetResult<(), Self> {
        path.write(self.cfg.exec_file.unwrap_or_default().as_bytes());
        Ok(())
    }
}

impl Auxv for TestTarget {
    fn get_auxv(&mut self, auxv: &mut AuxvWriter<'_>) -> TargetResult<(), Self> {
        for &(kind, value) in self.cfg.auxv.unwrap_or_default() {
            auxv.entry(kind.to_le_bytes(), value.to_le_bytes());
        }
        Ok(())
    }
}

impl Libraries for TestTarget {
    fn get_libraries(&mut self, xml: &mut XmlRequest<'_>) -> TargetResult<(), Self> {
        let write = self.cfg.libraries.ok_or(TargetError::NonFatal)?;
        write_cached(xml, self.cfg.libraries_cache.as_mut(), write)?;
        Ok(())
    }
}

impl LibrariesSvr4 for TestTarget {
    fn get_libraries_svr4(&mut self, xml: &mut XmlRequest<'_>) -> TargetResult<(), Self> {
        let write = self.cfg.libraries_svr4.ok_or(TargetError::NonFatal)?;
        write(xml.without_cache());
        Ok(())
    }
}

impl SectionOffsets for TestTarget {
    fn get_section_offsets(&mut self) -> Result<Offsets<u32>, Self::Error> {
        self.cfg.section_offsets.map(|f| f()).ok_or("no offsets")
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
