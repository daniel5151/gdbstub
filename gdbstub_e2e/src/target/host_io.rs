//! Host I/O, backed by a set of in-memory files.

use super::TestTarget;
use super::log_call;
use super::support;
use super::text;
use gdbstub::target::ext::host_io::FsKind;
use gdbstub::target::ext::host_io::HostIo;
use gdbstub::target::ext::host_io::HostIoClose;
use gdbstub::target::ext::host_io::HostIoCloseOps;
use gdbstub::target::ext::host_io::HostIoErrno;
use gdbstub::target::ext::host_io::HostIoError;
use gdbstub::target::ext::host_io::HostIoFstat;
use gdbstub::target::ext::host_io::HostIoFstatOps;
use gdbstub::target::ext::host_io::HostIoOpen;
use gdbstub::target::ext::host_io::HostIoOpenFlags;
use gdbstub::target::ext::host_io::HostIoOpenMode;
use gdbstub::target::ext::host_io::HostIoOpenOps;
use gdbstub::target::ext::host_io::HostIoPread;
use gdbstub::target::ext::host_io::HostIoPreadOps;
use gdbstub::target::ext::host_io::HostIoPwrite;
use gdbstub::target::ext::host_io::HostIoPwriteOps;
use gdbstub::target::ext::host_io::HostIoReadlink;
use gdbstub::target::ext::host_io::HostIoReadlinkOps;
use gdbstub::target::ext::host_io::HostIoResult;
use gdbstub::target::ext::host_io::HostIoSetfs;
use gdbstub::target::ext::host_io::HostIoSetfsOps;
use gdbstub::target::ext::host_io::HostIoStat;
use gdbstub::target::ext::host_io::HostIoUnlink;
use gdbstub::target::ext::host_io::HostIoUnlinkOps;

impl TestTarget {
    fn file(&mut self, fd: u32) -> HostIoResult<&mut Vec<u8>, Self> {
        self.fds
            .get(fd as usize)
            .and_then(|path| self.files.get_mut(path.as_ref()?))
            .ok_or(HostIoError::Errno(HostIoErrno::EBADF))
    }
}

impl HostIo for TestTarget {
    support! {
        fn support_open -> HostIoOpenOps<'_, Self>;
        fn support_close -> HostIoCloseOps<'_, Self>;
        fn support_pread -> HostIoPreadOps<'_, Self>;
        fn support_pwrite -> HostIoPwriteOps<'_, Self>;
        fn support_fstat -> HostIoFstatOps<'_, Self>;
        fn support_unlink -> HostIoUnlinkOps<'_, Self>;
        fn support_readlink -> HostIoReadlinkOps<'_, Self>;
        fn support_setfs -> HostIoSetfsOps<'_, Self>;
    }
}

impl HostIoOpen for TestTarget {
    fn open(
        &mut self,
        filename: &[u8],
        flags: HostIoOpenFlags,
        mode: HostIoOpenMode,
    ) -> HostIoResult<u32, Self> {
        let path = text(filename);
        log_call!(
            self,
            "open({path}, {:#x}, {:#o})",
            flags.bits(),
            mode.bits()
        );
        if flags.contains(HostIoOpenFlags::O_CREAT) {
            self.files.entry(path.clone()).or_default();
        }
        match self.files.get_mut(&path) {
            None => return Err(HostIoError::Errno(HostIoErrno::ENOENT)),
            Some(data) if flags.contains(HostIoOpenFlags::O_TRUNC) => data.clear(),
            Some(_) => {}
        }
        self.fds.push(Some(path));
        Ok(self.fds.len() as u32 - 1)
    }
}

impl HostIoClose for TestTarget {
    fn close(&mut self, fd: u32) -> HostIoResult<(), Self> {
        log_call!(self, "close(fd={fd})");
        match self.fds.get_mut(fd as usize).and_then(Option::take) {
            Some(_) => Ok(()),
            None => Err(HostIoError::Errno(HostIoErrno::EBADF)),
        }
    }
}

impl HostIoPread for TestTarget {
    fn pread(
        &mut self,
        fd: u32,
        count: usize,
        offset: u64,
        buf: &mut [u8],
    ) -> HostIoResult<usize, Self> {
        let data = self.file(fd)?;
        let data = data.get(offset as usize..).unwrap_or(&[]);
        let len = data.len().min(count).min(buf.len());
        buf[..len].copy_from_slice(&data[..len]);
        Ok(len)
    }
}

impl HostIoPwrite for TestTarget {
    fn pwrite(&mut self, fd: u32, offset: u32, data: &[u8]) -> HostIoResult<u32, Self> {
        log_call!(self, "pwrite(fd={fd}, offset={offset}, \"{}\")", text(data));
        let file = self.file(fd)?;
        let end = offset as usize + data.len();
        if file.len() < end {
            file.resize(end, 0);
        }
        file[offset as usize..end].copy_from_slice(data);
        Ok(data.len() as u32)
    }
}

impl HostIoFstat for TestTarget {
    fn fstat(&mut self, fd: u32) -> HostIoResult<HostIoStat, Self> {
        let size = self.file(fd)?.len() as u64;
        Ok(HostIoStat {
            st_dev: 0,
            st_ino: 0,
            st_mode: HostIoOpenMode::S_IFREG | HostIoOpenMode::S_IRUSR,
            st_nlink: 1,
            st_uid: 0,
            st_gid: 0,
            st_rdev: 0,
            st_size: size,
            st_blksize: 1,
            st_blocks: size,
            st_atime: 0,
            st_mtime: 0,
            st_ctime: 0,
        })
    }
}

impl HostIoUnlink for TestTarget {
    fn unlink(&mut self, filename: &[u8]) -> HostIoResult<(), Self> {
        let path = text(filename);
        log_call!(self, "unlink({path})");
        match self.files.remove(&path) {
            Some(_) => Ok(()),
            None => Err(HostIoError::Errno(HostIoErrno::ENOENT)),
        }
    }
}

impl HostIoReadlink for TestTarget {
    fn readlink(&mut self, filename: &[u8], buf: &mut [u8]) -> HostIoResult<usize, Self> {
        log_call!(self, "readlink({})", text(filename));
        // the only link there is, is the one to the current executable
        match self.cfg.exec_file {
            Some(path) if filename == b"/proc/1/exe" => {
                buf[..path.len()].copy_from_slice(path.as_bytes());
                Ok(path.len())
            }
            _ => Err(HostIoError::Errno(HostIoErrno::ENOENT)),
        }
    }
}

impl HostIoSetfs for TestTarget {
    fn setfs(&mut self, fs: FsKind) -> HostIoResult<(), Self> {
        log_call!(self, "setfs({fs:?})");
        Ok(())
    }
}
