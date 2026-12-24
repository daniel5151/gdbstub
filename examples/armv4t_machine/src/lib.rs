//! Shared armv4t emulation core used by various examples and tests around the
//! `gdbstub` repo.
//!
//! Not modeled after any real system in particular.

use armv4t_emu::Cpu;
use armv4t_emu::ExampleMem;
use armv4t_emu::Memory;
use armv4t_emu::Mode;
use armv4t_emu::reg;
use object::Object;
use object::ObjectSegment;
use std::collections::VecDeque;

/// Initial value of `lr`. Returning here ends the program.
pub const EXIT_ADDR: u32 = 0x1234_5678;

/// Initial value of `sp`, shared by all CPUs.
const STACK_TOP: u32 = 0x1000_0000;

/// Reading a byte from here tells the guest which CPU it's running on: `0xaa`
/// on the first one, and `0x55` on any other.
const CPU_ID_ADDR: u32 = 0xffff_4200;

/// How far to run a CPU.
#[derive(Clone, Copy, Debug)]
pub enum Action {
    /// A single instruction.
    Step,
    /// Until the PC leaves `start..end`.
    RangeStep(u32, u32),
    /// Until something else comes up.
    Continue,
}

/// Which kind of access a watchpoint triggers on.
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchKind {
    Read,
    Write,
    ReadWrite,
}

/// Triggers on accesses to `addr..addr + len`.
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Watchpoint {
    pub addr: u32,
    pub len: u32,
    pub kind: WatchKind,
}

/// Something of note happened while executing an instruction.
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// Finished executing a `Step` or `RangeStep`.
    Step,
    SwBreak,
    HwBreak,
    Watch(WatchKind, u32),
    SyscallEntry(u32),
    SyscallReturn(u32),
    Exited(u8),
    /// Hit the beginning of history while executing in reverse.
    HistoryStart,
}

/// Which syscalls to stop on.
#[allow(missing_docs)]
pub enum CatchSyscalls {
    None,
    All,
    Only(Vec<u32>),
}

struct Undo {
    cpu: usize,
    state: Cpu,
    mem: Vec<(u32, u8)>,
}

/// A loadable part of the guest. Anything past the end of `data` is zeroed.
struct Segment {
    addr: u32,
    data: Vec<u8>,
    size: usize,
}

/// One or more CPUs, the memory that they share, and the state of the debug
/// facilities that are built into them.
#[allow(missing_docs)]
pub struct Machine {
    pub cpus: Vec<Cpu>,
    pub mem: ExampleMem,
    pub catch_syscalls: CatchSyscalls,

    sw_breakpoints: Vec<u32>,
    hw_breakpoints: Vec<u32>,
    watchpoints: Vec<Watchpoint>,
    /// Which CPUs are currently stopped on entry to a syscall.
    in_syscall: Vec<bool>,
    history: VecDeque<Undo>,
    max_history: usize,
    entry: u32,
    segments: Vec<Segment>,
}

impl Machine {
    /// Create a system with the given number of CPUs, ready to run the guest
    /// that's in `elf`. Without one, memory is zeroed, and CPUs start at
    /// address 0.
    ///
    /// Up to `max_history` instructions can be executed in reverse.
    pub fn new(
        cpus: usize,
        elf: Option<&[u8]>,
        max_history: usize,
    ) -> Result<Machine, object::Error> {
        let mut entry = 0;
        let mut segments = vec![];
        if let Some(data) = elf {
            let elf = object::File::parse(data)?;
            entry = elf.entry() as u32;
            for segment in elf.segments() {
                segments.push(Segment {
                    addr: segment.address() as u32,
                    data: segment.data()?.to_vec(),
                    // NOTE: this includes the zeroes that make up `.bss`
                    size: segment.size() as usize,
                });
            }
        }

        let mut machine = Machine {
            cpus: vec![Cpu::new(); cpus],
            mem: ExampleMem::new(),
            sw_breakpoints: vec![],
            hw_breakpoints: vec![],
            watchpoints: vec![],
            catch_syscalls: CatchSyscalls::None,
            in_syscall: vec![false; cpus],
            history: VecDeque::new(),
            max_history,
            entry,
            segments,
        };
        machine.reset();
        Ok(machine)
    }

    /// (Re)load the guest, reset all CPUs, and forget all history.
    ///
    /// Breakpoints and the like stay in place.
    pub fn reset(&mut self) {
        for segment in &self.segments {
            let bytes = segment.data.iter().copied().chain(std::iter::repeat(0));
            for (addr, byte) in (segment.addr..=u32::MAX).zip(bytes.take(segment.size)) {
                self.mem.w8(addr, byte);
            }
        }

        for cpu in &mut self.cpus {
            *cpu = Cpu::new();
            cpu.reg_set(Mode::User, reg::CPSR, 0x10); // user mode
            cpu.reg_set(Mode::User, reg::SP, STACK_TOP);
            cpu.reg_set(Mode::User, reg::LR, EXIT_ADDR);
            cpu.reg_set(Mode::User, reg::PC, self.entry);
        }
        self.in_syscall.fill(false);
        self.history.clear();
    }

    /// Add a software breakpoint at `addr`.
    pub fn add_sw_breakpoint(&mut self, addr: u32) {
        self.sw_breakpoints.push(addr);
    }

    /// Remove a software breakpoint. Returns `false` if there was none.
    pub fn remove_sw_breakpoint(&mut self, addr: u32) -> bool {
        remove_first(&mut self.sw_breakpoints, &addr)
    }

    /// Add a hardware breakpoint at `addr`.
    pub fn add_hw_breakpoint(&mut self, addr: u32) {
        self.hw_breakpoints.push(addr);
    }

    /// Remove a hardware breakpoint. Returns `false` if there was none.
    pub fn remove_hw_breakpoint(&mut self, addr: u32) -> bool {
        remove_first(&mut self.hw_breakpoints, &addr)
    }

    /// Add a watchpoint.
    pub fn add_watchpoint(&mut self, watchpoint: Watchpoint) {
        self.watchpoints.push(watchpoint);
    }

    /// Remove a watchpoint. Returns `false` if there was none.
    pub fn remove_watchpoint(&mut self, watchpoint: Watchpoint) -> bool {
        remove_first(&mut self.watchpoints, &watchpoint)
    }

    /// Remove all breakpoints and watchpoints.
    pub fn clear_breakpoints(&mut self) {
        self.sw_breakpoints.clear();
        self.hw_breakpoints.clear();
        self.watchpoints.clear();
    }

    #[allow(missing_docs)]
    pub fn pc(&self, cpu: usize) -> u32 {
        self.cpus[cpu].reg_get(Mode::User, reg::PC)
    }

    /// The number of the syscall made by the (ARM) instruction at `addr`, if
    /// it is one.
    pub fn syscall_at(&mut self, addr: u32) -> Option<u32> {
        let insn = self.mem.r32(addr);
        (insn & 0x0f00_0000 == 0x0f00_0000).then_some(insn & 0x00ff_ffff)
    }

    /// Execute a single instruction on `cpu`.
    ///
    /// Returns `None` if there's no reason to stop, and `action` allows for
    /// executing more instructions.
    pub fn exec(&mut self, cpu: usize, action: Action) -> Option<Stop> {
        let before = self.cpus[cpu];
        let pc = self.pc(cpu);

        let syscall = self.syscall_at(pc).filter(|_| !before.thumb_mode());
        if let Some(num) = syscall {
            let caught = match &self.catch_syscalls {
                CatchSyscalls::None => false,
                CatchSyscalls::All => true,
                CatchSyscalls::Only(nums) => nums.contains(&num),
            };
            let entering = !std::mem::take(&mut self.in_syscall[cpu]);
            if caught && entering {
                self.in_syscall[cpu] = true;
                return Some(Stop::SyscallEntry(num));
            }
            self.cpus[cpu].reg_set(Mode::User, reg::PC, pc + 4);
            self.record(cpu, before, vec![]);
            if caught {
                return Some(Stop::SyscallReturn(num));
            }
        } else {
            let mut bus = Bus {
                cpu,
                mem: &mut self.mem,
                watchpoints: &self.watchpoints,
                writes: vec![],
                hit: None,
            };
            self.cpus[cpu].step(&mut bus);

            let Bus { writes, hit, .. } = bus;
            if let Some((kind, addr)) = hit {
                // pretend that the instruction never executed
                self.cpus[cpu] = before;
                return Some(Stop::Watch(kind, addr));
            }

            let mut undo = vec![];
            for (addr, val) in writes {
                undo.push((addr, self.mem.r8(addr)));
                self.mem.w8(addr, val);
            }
            self.record(cpu, before, undo);
        }

        let pc = self.pc(cpu);
        if pc == EXIT_ADDR {
            return Some(Stop::Exited(self.cpus[cpu].reg_get(Mode::User, 0) as u8));
        }
        if let Some(stop) = self.breakpoint_at(pc) {
            return Some(stop);
        }
        match action {
            Action::Step => Some(Stop::Step),
            Action::RangeStep(start, end) if !(start..end).contains(&pc) => Some(Stop::Step),
            Action::RangeStep(..) | Action::Continue => None,
        }
    }

    fn breakpoint_at(&self, pc: u32) -> Option<Stop> {
        if self.sw_breakpoints.contains(&pc) {
            Some(Stop::SwBreak)
        } else if self.hw_breakpoints.contains(&pc) {
            Some(Stop::HwBreak)
        } else {
            None
        }
    }

    fn record(&mut self, cpu: usize, state: Cpu, mem: Vec<(u32, u8)>) {
        if self.max_history == 0 {
            return;
        }
        if self.history.len() == self.max_history {
            self.history.pop_front();
        }
        self.history.push_back(Undo { cpu, state, mem });
    }

    /// Undo the most recently executed instruction. Returns which CPU it was
    /// executed on.
    pub fn exec_reverse(&mut self, action: Action) -> (usize, Option<Stop>) {
        let Some(undo) = self.history.pop_back() else {
            self.in_syscall.fill(false);
            return (0, Some(Stop::HistoryStart));
        };
        // whatever it was about to enter, it's no longer about to
        self.in_syscall[undo.cpu] = false;
        self.cpus[undo.cpu] = undo.state;
        for (addr, val) in undo.mem.into_iter().rev() {
            self.mem.w8(addr, val);
        }

        let stop = self.breakpoint_at(self.pc(undo.cpu)).or(match action {
            Action::Step => Some(Stop::Step),
            _ => None,
        });
        (undo.cpu, stop)
    }
}

/// Remove the first copy of `item`. Returns `false` if there was none.
fn remove_first<T: PartialEq>(items: &mut Vec<T>, item: &T) -> bool {
    let index = items.iter().position(|x| x == item);
    index.map(|i| items.remove(i)).is_some()
}

/// Checks accesses against watchpoints, and holds off on performing any writes
/// until it's clear that none of them got hit.
struct Bus<'a> {
    cpu: usize,
    mem: &'a mut ExampleMem,
    watchpoints: &'a [Watchpoint],
    writes: Vec<(u32, u8)>,
    hit: Option<(WatchKind, u32)>,
}

impl Bus<'_> {
    fn check(&mut self, addr: u32, len: u32, is_write: bool) {
        let hit = self.watchpoints.iter().find(|w| {
            let kind_matches = match w.kind {
                WatchKind::Write => is_write,
                WatchKind::Read => !is_write,
                WatchKind::ReadWrite => true,
            };
            let end = |addr: u32, len: u32| u64::from(addr) + u64::from(len);
            kind_matches
                && u64::from(addr) < end(w.addr, w.len)
                && u64::from(w.addr) < end(addr, len)
        });
        if let Some(w) = hit {
            self.hit.get_or_insert((w.kind, w.addr));
        }
    }

    fn write(&mut self, addr: u32, bytes: &[u8]) {
        self.check(addr, bytes.len() as u32, true);
        self.writes.extend((addr..).zip(bytes.iter().copied()));
    }
}

impl Memory for Bus<'_> {
    fn r8(&mut self, addr: u32) -> u8 {
        self.check(addr, 1, false);
        match addr {
            CPU_ID_ADDR if self.cpu == 0 => 0xaa,
            CPU_ID_ADDR => 0x55,
            _ => self.mem.r8(addr),
        }
    }

    fn r16(&mut self, addr: u32) -> u16 {
        self.check(addr, 2, false);
        self.mem.r16(addr)
    }

    fn r32(&mut self, addr: u32) -> u32 {
        self.check(addr, 4, false);
        self.mem.r32(addr)
    }

    fn w8(&mut self, addr: u32, val: u8) {
        self.write(addr, &val.to_le_bytes());
    }

    fn w16(&mut self, addr: u32, val: u16) {
        self.write(addr, &val.to_le_bytes());
    }

    fn w32(&mut self, addr: u32, val: u32) {
        self.write(addr, &val.to_le_bytes());
    }
}
