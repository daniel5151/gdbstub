//! Extended mode, and everything that configures newly spawned processes.

use super::TestTarget;
use super::log_call;
use super::support;
use super::text;
use gdbstub::common::Pid;
use gdbstub::target::TargetResult;
use gdbstub::target::ext::extended_mode::Args;
use gdbstub::target::ext::extended_mode::AttachKind;
use gdbstub::target::ext::extended_mode::ConfigureAslr;
use gdbstub::target::ext::extended_mode::ConfigureAslrOps;
use gdbstub::target::ext::extended_mode::ConfigureEnv;
use gdbstub::target::ext::extended_mode::ConfigureEnvOps;
use gdbstub::target::ext::extended_mode::ConfigureStartupShell;
use gdbstub::target::ext::extended_mode::ConfigureStartupShellOps;
use gdbstub::target::ext::extended_mode::ConfigureWorkingDir;
use gdbstub::target::ext::extended_mode::ConfigureWorkingDirOps;
use gdbstub::target::ext::extended_mode::CurrentActivePid;
use gdbstub::target::ext::extended_mode::CurrentActivePidOps;
use gdbstub::target::ext::extended_mode::ExtendedMode;
use gdbstub::target::ext::extended_mode::ShouldTerminate;

impl ExtendedMode for TestTarget {
    fn run(&mut self, filename: Option<&[u8]>, args: Args<'_, '_>) -> TargetResult<Pid, Self> {
        let filename = filename.map(text);
        let args: Vec<String> = args.map(text).collect();
        log_call!(self, "run({filename:?}, {args:?})");
        self.check_fail()?;
        self.reset();
        Ok(Pid::MIN)
    }

    fn attach(&mut self, pid: Pid) -> TargetResult<(), Self> {
        log_call!(self, "attach({pid})");
        self.check_fail()?;
        Ok(())
    }

    fn query_if_attached(&mut self, _pid: Pid) -> TargetResult<AttachKind, Self> {
        Ok(AttachKind::Run)
    }

    fn kill(&mut self, pid: Option<Pid>) -> TargetResult<ShouldTerminate, Self> {
        log_call!(self, "kill({pid:?})");
        Ok(ShouldTerminate::No)
    }

    fn restart(&mut self) -> Result<(), Self::Error> {
        log_call!(self, "restart()");
        self.reset();
        Ok(())
    }

    support! {
        fn support_configure_aslr -> ConfigureAslrOps<'_, Self>;
        fn support_configure_env -> ConfigureEnvOps<'_, Self>;
        fn support_configure_startup_shell -> ConfigureStartupShellOps<'_, Self>;
        fn support_configure_working_dir -> ConfigureWorkingDirOps<'_, Self>;
        fn support_current_active_pid -> CurrentActivePidOps<'_, Self>;
    }
}

impl ConfigureAslr for TestTarget {
    fn cfg_aslr(&mut self, enabled: bool) -> TargetResult<(), Self> {
        log_call!(self, "cfg_aslr(enabled={enabled})");
        Ok(())
    }
}

impl ConfigureEnv for TestTarget {
    fn set_env(&mut self, key: &[u8], val: Option<&[u8]>) -> TargetResult<(), Self> {
        log_call!(self, "set_env({}, {:?})", text(key), val.map(text));
        Ok(())
    }

    fn remove_env(&mut self, key: &[u8]) -> TargetResult<(), Self> {
        log_call!(self, "remove_env({})", text(key));
        Ok(())
    }

    fn reset_env(&mut self) -> TargetResult<(), Self> {
        log_call!(self, "reset_env()");
        Ok(())
    }
}

impl ConfigureStartupShell for TestTarget {
    fn cfg_startup_with_shell(&mut self, enabled: bool) -> TargetResult<(), Self> {
        log_call!(self, "cfg_startup_with_shell(enabled={enabled})");
        Ok(())
    }
}

impl ConfigureWorkingDir for TestTarget {
    fn cfg_working_dir(&mut self, dir: Option<&[u8]>) -> TargetResult<(), Self> {
        log_call!(self, "cfg_working_dir({:?})", dir.map(text));
        // GDB also sends this if there's no working directory to begin with
        if self.cfg.fail.is_some() && dir.is_some() {
            return Err(std::io::Error::from(std::io::ErrorKind::NotFound).into());
        }
        Ok(())
    }
}

impl CurrentActivePid for TestTarget {
    fn current_active_pid(&mut self) -> Result<Pid, Self::Error> {
        Ok(Pid::MIN)
    }
}
