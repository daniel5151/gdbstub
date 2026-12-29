//! A minimal target that only exposes registers.
//!
//! Works with any [`Arch`], allowing e2e tests to check that debuggers and
//! `gdbstub` agree on register layouts across architectures.

use crate::log::Log;
use crate::log::log_call;
use crate::session::Socket;
use crate::session::Stub;
use gdbstub::arch::Arch;
use gdbstub::arch::RegisterTable;
use gdbstub::arch::for_each_register;
use gdbstub::stub::GdbStubBuilder;
use gdbstub::stub::GdbStubError;
use gdbstub::stub::state_machine::GdbStubState;
use gdbstub::target::Target;
use gdbstub::target::TargetDescriptionXml;
use gdbstub::target::TargetError;
use gdbstub::target::TargetResult;
use gdbstub::target::ext::base::BaseOps;
use gdbstub::target::ext::base::single_register_access::Availability;
use gdbstub::target::ext::base::single_register_access::SingleRegisterAccess;
use gdbstub::target::ext::base::single_register_access::SingleRegisterAccessOps;
use gdbstub::target::ext::base::singlethread::SingleThreadBase;
use gdbstub::target::ext::base::unavailable_registers::RegisterSet;
use gdbstub::target::ext::base::unavailable_registers::UnavailableRegisters;
use gdbstub::target::ext::base::unavailable_registers::UnavailableRegistersOps;
use std::collections::BTreeMap;
use std::os::unix::net::UnixStream;

/// How debuggers can access registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Bulk (`g`/`G`) access only.
    Bulk,
    /// Both bulk access and [`SingleRegisterAccess`] (`p`/`P`).
    Both,
}

/// A single register. See [`Registers::list`].
#[derive(Clone, Debug)]
#[allow(missing_docs)]
pub struct Register {
    pub name: String,
    pub on_demand: bool,
    pub value: Vec<u8>,
}

type Inspect<A> = fn(<A as Arch>::Registers<'_>) -> String;

/// See the [module level documentation](self).
pub struct Registers<A> {
    arch: Raw<A>,
    access: Access,
    xml: TargetDescriptionXml,
    packet_buffer: Option<usize>,
    regs: BTreeMap<u16, Register>,
    unavailable: Vec<u16>,
    inspect: Box<dyn Fn(&A, &mut [u8]) -> String + Send>,
    log: Log,
}

impl<A: Arch + 'static> Registers<A> {
    /// Fill each register byte with a distinct pattern derived from its
    /// register number and byte offset.
    pub fn new(arch: A, access: Access) -> Registers<A> {
        let mut regs = BTreeMap::new();
        for_each_register(&arch, |reg| {
            let value = initial_value(reg.num, reg.size);
            let (name, on_demand) = (reg.name.into(), reg.on_demand);
            let reg = (
                reg.num,
                Register {
                    name,
                    on_demand,
                    value,
                },
            );
            regs.extend([reg]);
        });
        Registers {
            arch: Raw(arch),
            access,
            xml: TargetDescriptionXml::Full,
            packet_buffer: None,
            regs,
            unavailable: vec![],
            inspect: Box::new(|_, _| String::new()),
            log: Log::default(),
        }
    }

    /// Include information in the log whenever registers are accessed in bulk.
    pub fn inspect(self, inspect: Inspect<A>) -> Registers<A> {
        Registers {
            inspect: Box::new(move |arch, buf| {
                inspect(arch.view_registers(buf).expect("wrong size"))
            }),
            ..self
        }
    }

    /// Make these registers unavailable. See [`UnavailableRegisters`].
    pub fn unavailable(mut self, names: &[&str]) -> Registers<A> {
        let num = |name: &str| self.regs.iter().find(|(_, reg)| reg.name == name);
        self.unavailable = (names.iter())
            .map(|name| {
                *num(name)
                    .unwrap_or_else(|| panic!("no such register: {name}"))
                    .0
            })
            .collect();
        self
    }

    /// See [`Target::use_target_description_xml`].
    pub fn xml(self, xml: TargetDescriptionXml) -> Registers<A> {
        Registers { xml, ..self }
    }

    /// See [`GdbStubBuilder::packet_buffer_size`].
    pub fn packet_buffer(self, size: usize) -> Registers<A> {
        let packet_buffer = Some(size);
        Registers {
            packet_buffer,
            ..self
        }
    }

    /// All registers in ascending register-number order.
    pub fn list(&self) -> Vec<Register> {
        self.regs.values().cloned().collect()
    }

    pub(crate) fn with_log(self, log: Log) -> Registers<A> {
        Registers { log, ..self }
    }

    fn name(&self, num: u16) -> &str {
        &self.regs[&num].name
    }
}

/// See [`Registers::new`].
pub fn initial_value(num: u16, size: usize) -> Vec<u8> {
    let first = (num as u8).wrapping_mul(37) ^ (num >> 8) as u8;
    (0..size)
        .map(|i| first.wrapping_add((i as u8).wrapping_mul(11)) | 1)
        .collect()
}

/// Provides raw access to an architecture's registers.
pub struct Raw<A>(A);

impl<A: Arch> Arch for Raw<A> {
    type Usize = A::Usize;
    type Registers<'a> = &'a mut [u8];
    type Register<'a> = (u16, &'a mut [u8]);
    type BreakpointKind = A::BreakpointKind;

    fn architecture(&self) -> Option<&str> {
        self.0.architecture()
    }

    fn describe_registers(&self, table: &mut RegisterTable<'_>) {
        self.0.describe_registers(table)
    }

    fn view_registers<'a>(&self, buf: &'a mut [u8]) -> Option<&'a mut [u8]> {
        Some(buf)
    }

    fn view_register<'a>(&self, num: u16, buf: &'a mut [u8]) -> Option<(u16, &'a mut [u8])> {
        Some((num, buf))
    }

    fn view_size(&self) -> usize {
        self.0.view_size()
    }

    fn register_size(&self, num: u16) -> Option<usize> {
        self.0.register_size(num)
    }
}

impl<A: Arch + 'static> Target for Registers<A> {
    type Arch = Raw<A>;
    type Error = &'static str;
    type Tid = ();

    fn arch(&self) -> &Raw<A> {
        &self.arch
    }

    fn base_ops(&mut self) -> BaseOps<'_, Raw<A>, Self::Error, ()> {
        BaseOps::SingleThread(self)
    }

    // there's nothing to run
    fn guard_rail_implicit_sw_breakpoints(&self) -> bool {
        true
    }

    fn use_target_description_xml(&self) -> TargetDescriptionXml {
        self.xml
    }
}

impl<A: Arch + 'static> SingleThreadBase for Registers<A> {
    fn read_registers(&mut self, buf: &mut [u8]) -> TargetResult<(), Self> {
        let mut rest = &mut *buf;
        for (num, reg) in self.regs.iter().filter(|(_, reg)| !reg.on_demand) {
            let (val, tail) = rest.split_at_mut(reg.value.len());
            if !self.unavailable.contains(num) {
                val.copy_from_slice(&reg.value);
            }
            rest = tail;
        }
        let info = (self.inspect)(&self.arch.0, buf);
        log_call!(self, "read_registers({info})");
        Ok(())
    }

    fn write_registers(&mut self, buf: &mut [u8]) -> TargetResult<(), Self> {
        let info = (self.inspect)(&self.arch.0, buf);
        log_call!(self, "write_registers({info})");
        let mut buf = &*buf;
        for (num, reg) in (self.regs.iter_mut()).filter(|(_, reg)| !reg.on_demand) {
            let (val, rest) = buf.split_at(reg.value.len());
            if !self.unavailable.contains(num) {
                reg.value.copy_from_slice(val);
            }
            buf = rest;
        }
        Ok(())
    }

    fn support_single_register_access(&mut self) -> Option<SingleRegisterAccessOps<'_, Self>> {
        match self.access {
            Access::Bulk => None,
            Access::Both => Some(self),
        }
    }

    fn support_unavailable_registers(&mut self) -> Option<UnavailableRegistersOps<'_, Self>> {
        match self.unavailable.is_empty() {
            true => None,
            false => Some(self),
        }
    }

    // prevent LLDB from probing memory excessively on connect
    fn read_addrs(&mut self, _start: A::Usize, _data: &mut [u8]) -> TargetResult<usize, Self> {
        Err(TargetError::NonFatal)
    }

    fn write_addrs(&mut self, _start: A::Usize, _data: &[u8]) -> TargetResult<(), Self> {
        Err(TargetError::NonFatal)
    }
}

impl<A: Arch + 'static> UnavailableRegisters for Registers<A> {
    fn read_some_registers(
        &mut self,
        buf: &mut [u8],
        unavailable: &mut RegisterSet<'_>,
        _tid: (),
    ) -> TargetResult<(), Self> {
        let mut rest = &*buf;
        for (num, reg) in self.regs.iter().filter(|(_, reg)| !reg.on_demand) {
            let (val, tail) = rest.split_at(reg.value.len());
            if self.unavailable.contains(num) {
                unavailable.insert(val);
            }
            rest = tail;
        }
        self.read_registers(buf)
    }
}

impl<A: Arch + 'static> SingleRegisterAccess for Registers<A> {
    fn read_register(
        &mut self,
        _tid: (),
        (num, buf): (u16, &mut [u8]),
    ) -> TargetResult<Availability, Self> {
        log_call!(self, "read_register({})", self.name(num));
        if self.unavailable.contains(&num) {
            return Ok(Availability::Unavailable);
        }
        buf.copy_from_slice(&self.regs[&num].value);
        Ok(Availability::Available)
    }

    fn write_register(&mut self, _tid: (), (num, val): (u16, &mut [u8])) -> TargetResult<(), Self> {
        if self.unavailable.contains(&num) {
            log_call!(self, "write_register({}, unavailable)", self.name(num));
            return Err(TargetError::NonFatal);
        }
        log_call!(self, "write_register({}, {val:02x?})", self.name(num));
        let reg = self.regs.get_mut(&num).ok_or(TargetError::NonFatal)?;
        reg.value.copy_from_slice(val);
        Ok(())
    }
}

impl<A: Arch + Send + 'static> Stub for Registers<A> {
    fn run(&mut self, socket: UnixStream, log: Log) -> Result<String, String> {
        let err = |e: GdbStubError<&'static str, std::io::Error>| e.to_string();
        let socket = Socket::new(socket, log).map_err(|e| e.to_string())?;
        let mut builder = GdbStubBuilder::new(socket);
        if let Some(size) = self.packet_buffer {
            builder = builder.packet_buffer_size(size);
        }
        let stub = builder.build().map_err(|e| e.to_string())?;
        let (mut gdb, mut token) = stub.run_state_machine(self).map_err(err)?;
        loop {
            token = match gdb.state(token) {
                GdbStubState::Idle(mut gdb) => {
                    let Some(byte) = gdb.borrow_conn().recv() else {
                        return Ok("client hung up".into());
                    };
                    gdb.incoming_data(self, byte).map_err(err)?
                }
                GdbStubState::CtrlCInterrupt(gdb) => gdb.interrupt_handled(),
                GdbStubState::Running(_) => return Err("resuming isn't supported".into()),
                GdbStubState::Disconnected(gdb) => {
                    return Ok(format!("{:?}", gdb.get_reason()));
                }
            }
        }
    }
}
