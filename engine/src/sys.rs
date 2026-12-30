//! macOS 系统调用封装：批量读属性、按目录句柄操作、空间查询。
use std::ffi::{CStr, CString};
use std::io;
use std::os::fd::RawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

const ATTR_BIT_MAP_COUNT: u16 = 5;
const CMN_NAME: u32 = 0x1;
const CMN_OBJTYPE: u32 = 0x8;
const CMN_MODTIME: u32 = 0x400;
const CMN_FLAGS: u32 = 0x40000;
const CMN_FILEID: u32 = 0x0200_0000;
const CMN_ERROR: u32 = 0x2000_0000;
const CMN_RETURNED: u32 = 0x8000_0000;
const CMN_DEVID: u32 = 0x2;
const FILE_LINKCOUNT: u32 = 0x1;
const FILE_ALLOCSIZE: u32 = 0x4;
const FILE_DATALENGTH: u32 = 0x200;
const EXT_PRIVATESIZE: u32 = 0x8;
const EXT_CLONEID: u32 = 0x100;
const EXT_CLONE_REFCNT: u32 = 0x1000;
const FSOPT_ATTR_CMN_EXTENDED: u64 = 0x20;
pub const SF_DATALESS: u32 = 0x4000_0000;

#[repr(C)]
#[derive(Default)]
struct AttrList {
    count: u16,
    reserved: u16,
    common: u32,
    vol: u32,
    dir: u32,
    file: u32,
    fork: u32,
}

extern "C" {
    fn getattrlistbulk(fd: i32, al: *mut AttrList, buf: *mut libc::c_void, size: usize, opts: u64) -> i32;
    fn setiopolicy_np(iotype: i32, scope: i32, policy: i32) -> i32;
    fn pthread_set_qos_class_self_np(qos: u32, rel: i32) -> i32;
    fn renamex_np(from: *const libc::c_char, to: *const libc::c_char, flags: u32) -> i32;
    fn clonefile(src: *const libc::c_char, dst: *const libc::c_char, flags: u32) -> i32;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    File,
    Dir,
    Link,
    Other,
}

pub struct Entry<'a> {
    pub name: &'a [u8],
    pub kind: Kind,
    pub dev: i32,
    pub ino: u64,
    pub nlink: u32,
    pub alloc: u64,
    pub size: u64,
    pub mtime: i64,
    pub flags: u32,
    /// 删掉后立刻能释放的字节数；只有 ext=true 时有值
    pub private: Option<u64>,
    pub clone_id: u64,
    pub clone_ref: u32,
}

pub struct Fd(pub RawFd);
impl Drop for Fd {
    fn drop(&mut self) {
        unsafe { libc::close(self.0) };
    }
}

pub fn cstr(p: &Path) -> io::Result<CString> {
    CString::new(p.as_os_str().as_bytes()).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "路径含空字符"))
}

fn ck(r: i32) -> io::Result<i32> {
    if r < 0 { Err(io::Error::last_os_error()) } else { Ok(r) }
}

/// 打开目录，不跟随符号链接。
pub fn open_dir(p: &Path) -> io::Result<Fd> {
    let c = cstr(p)?;
    ck(unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) }).map(Fd)
}

pub fn open_dir_at(fd: RawFd, name: &CStr) -> io::Result<Fd> {
    ck(unsafe { libc::openat(fd, name.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) }).map(Fd)
}

pub fn fstat(fd: RawFd) -> io::Result<libc::stat> {
    let mut st = unsafe { std::mem::zeroed() };
    ck(unsafe { libc::fstat(fd, &mut st) }).map(|_| st)
}

pub fn lstat(p: &Path) -> io::Result<libc::stat> {
    let c = cstr(p)?;
    let mut st = unsafe { std::mem::zeroed() };
    ck(unsafe { libc::lstat(c.as_ptr(), &mut st) }).map(|_| st)
}

pub fn lstat_at(fd: RawFd, name: &CStr) -> io::Result<libc::stat> {
    let mut st = unsafe { std::mem::zeroed() };
    ck(unsafe { libc::fstatat(fd, name.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) }).map(|_| st)
}

pub fn unlink_at(fd: RawFd, name: &CStr, dir: bool) -> io::Result<()> {
    ck(unsafe { libc::unlinkat(fd, name.as_ptr(), if dir { libc::AT_REMOVEDIR } else { 0 }) }).map(|_| ())
}

pub fn rename_at(fd: RawFd, from: &CStr, to: &CStr) -> io::Result<()> {
    ck(unsafe { libc::renameat(fd, from.as_ptr(), fd, to.as_ptr()) }).map(|_| ())
}

/// 改名，目标已存在时失败，不覆盖。
pub fn rename_excl(from: &Path, to: &Path) -> io::Result<()> {
    let (a, b) = (cstr(from)?, cstr(to)?);
    ck(unsafe { renamex_np(a.as_ptr(), b.as_ptr(), 0x4) }).map(|_| ())
}

pub fn clone_file(from: &Path, to: &Path) -> io::Result<()> {
    let (a, b) = (cstr(from)?, cstr(to)?);
    ck(unsafe { clonefile(a.as_ptr(), b.as_ptr(), 0) }).map(|_| ())
}

pub fn is_dir(st: &libc::stat) -> bool {
    st.st_mode & libc::S_IFMT == libc::S_IFDIR
}
pub fn is_link(st: &libc::stat) -> bool {
    st.st_mode & libc::S_IFMT == libc::S_IFLNK
}

/// 扫描线程的设置：不触发云端文件下载；后台时用最低优先级并限制磁盘读写。
pub fn setup_scan_thread(background: bool) {
    unsafe {
        setiopolicy_np(3, 1, 1); // VFS_MATERIALIZE_DATALESS_FILES, THREAD, OFF
        if background {
            setiopolicy_np(0, 1, 3); // DISK, THREAD, THROTTLE
        }
        pthread_set_qos_class_self_np(if background { 0x09 } else { 0x19 }, 0);
    }
}

fn rd<T: Copy>(b: &[u8], at: &mut usize) -> Option<T> {
    let n = std::mem::size_of::<T>();
    if *at + n > b.len() {
        return None;
    }
    let v = unsafe { std::ptr::read_unaligned(b.as_ptr().add(*at) as *const T) };
    *at += n;
    Some(v)
}

/// 批量读一个目录。ext=true 时额外读独占大小和克隆编号（更慢）。
pub fn read_dir_bulk(fd: RawFd, ext: bool, buf: &mut Vec<u8>, mut f: impl FnMut(Entry)) -> io::Result<()> {
    if buf.len() < 256 * 1024 {
        buf.resize(256 * 1024, 0);
    }
    let mut al = AttrList {
        count: ATTR_BIT_MAP_COUNT,
        common: CMN_RETURNED | CMN_NAME | CMN_DEVID | CMN_OBJTYPE | CMN_MODTIME | CMN_FLAGS | CMN_FILEID | CMN_ERROR,
        file: FILE_LINKCOUNT | FILE_ALLOCSIZE | FILE_DATALENGTH,
        fork: if ext { EXT_PRIVATESIZE | EXT_CLONEID | EXT_CLONE_REFCNT } else { 0 },
        ..Default::default()
    };
    let opts = if ext { FSOPT_ATTR_CMN_EXTENDED } else { 0 };
    loop {
        let n = unsafe { getattrlistbulk(fd, &mut al, buf.as_mut_ptr() as *mut _, buf.len(), opts) };
        if n < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        if n == 0 {
            return Ok(());
        }
        let mut off = 0usize;
        for _ in 0..n {
            let mut p = off;
            let Some(len) = rd::<u32>(buf, &mut p) else { break };
            let end = (off + len as usize).min(buf.len());
            let b = &buf[..end];
            if let Some(e) = parse(b, p) {
                f(e);
            }
            off = end;
        }
    }
}

fn parse(b: &[u8], mut p: usize) -> Option<Entry<'_>> {
    let ret: [u32; 5] = rd(b, &mut p)?;
    let (c, fa, fk) = (ret[0], ret[3], ret[4]);
    if c & CMN_ERROR != 0 && rd::<u32>(b, &mut p)? != 0 {
        return None;
    }
    let mut e = Entry { name: b"", kind: Kind::Other, dev: 0, ino: 0, nlink: 1, alloc: 0, size: 0, mtime: 0, flags: 0, private: None, clone_id: 0, clone_ref: 0 };
    if c & CMN_NAME != 0 {
        let base = p;
        let doff: i32 = rd(b, &mut p)?;
        let dlen: u32 = rd(b, &mut p)?;
        let s = (base as i64 + doff as i64) as usize;
        e.name = b.get(s..s + (dlen as usize).saturating_sub(1))?;
    }
    if c & CMN_DEVID != 0 {
        e.dev = rd(b, &mut p)?;
    }
    if c & CMN_OBJTYPE != 0 {
        e.kind = match rd::<u32>(b, &mut p)? {
            1 => Kind::File,
            2 => Kind::Dir,
            5 => Kind::Link,
            _ => Kind::Other,
        };
    }
    if c & CMN_MODTIME != 0 {
        e.mtime = rd::<[i64; 2]>(b, &mut p)?[0];
    }
    if c & CMN_FLAGS != 0 {
        e.flags = rd(b, &mut p)?;
    }
    if c & CMN_FILEID != 0 {
        e.ino = rd(b, &mut p)?;
    }
    if fa & FILE_LINKCOUNT != 0 {
        e.nlink = rd(b, &mut p)?;
    }
    if fa & FILE_ALLOCSIZE != 0 {
        e.alloc = rd(b, &mut p)?;
    }
    if fa & FILE_DATALENGTH != 0 {
        e.size = rd(b, &mut p)?;
    }
    if fk & EXT_PRIVATESIZE != 0 {
        e.private = Some(rd::<i64>(b, &mut p)?.max(0) as u64);
    }
    if fk & EXT_CLONEID != 0 {
        e.clone_id = rd(b, &mut p)?;
    }
    if fk & EXT_CLONE_REFCNT != 0 {
        e.clone_ref = rd(b, &mut p)?;
    }
    if e.flags & SF_DATALESS != 0 {
        e.alloc = 0;
        e.private = e.private.map(|_| 0);
    }
    Some(e)
}

/// (总容量, 可用, 已用)
pub fn volume(p: &Path) -> io::Result<(u64, u64, u64)> {
    let c = cstr(p)?;
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    ck(unsafe { libc::statfs(c.as_ptr(), &mut st) })?;
    let b = st.f_bsize as u64;
    Ok((st.f_blocks * b, st.f_bavail as u64 * b, (st.f_blocks - st.f_bfree) * b))
}

/// 某个宗卷自己用掉的空间。APFS 的宗卷共用一个容器，statfs 给的是整个容器的数。
pub fn volume_own_used(p: &Path) -> io::Result<u64> {
    #[repr(C, packed(4))]
    struct Out { len: u32, used: i64 }
    let c = cstr(p)?;
    let mut al: libc::attrlist = unsafe { std::mem::zeroed() };
    al.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    al.volattr = 0x8000_0000 | 0x0080_0000; // ATTR_VOL_INFO | ATTR_VOL_SPACEUSED
    let mut o = Out { len: 0, used: 0 };
    ck(unsafe { libc::getattrlist(c.as_ptr(), &mut al as *mut _ as *mut _, &mut o as *mut _ as *mut _, std::mem::size_of::<Out>(), 0) })?;
    Ok(o.used.max(0) as u64)
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/var/empty"))
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// 在超时内运行一个绝对路径的程序，不经过 shell。超时会结束它自己启动的这个子进程。
pub fn run(bin: &Path, args: &[&str], cwd: Option<&Path>, env: &[(&str, &str)], secs: u64) -> io::Result<(bool, String, String)> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    if !bin.is_absolute() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "只运行绝对路径的程序"));
    }
    let mut c = Command::new(bin);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(d) = cwd {
        c.current_dir(d);
    }
    for (k, v) in env {
        c.env(k, v);
    }
    let mut ch = c.spawn()?;
    let (mut o, mut e) = (ch.stdout.take().unwrap(), ch.stderr.take().unwrap());
    let to = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = o.read_to_end(&mut s);
        String::from_utf8_lossy(&s).into_owned()
    });
    let te = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = e.read_to_end(&mut s);
        String::from_utf8_lossy(&s).into_owned()
    });
    let t0 = std::time::Instant::now();
    let status = loop {
        if let Some(s) = ch.try_wait()? {
            break s;
        }
        if t0.elapsed().as_secs() >= secs {
            let _ = ch.kill();
            let _ = ch.wait();
            return Err(io::Error::new(io::ErrorKind::TimedOut, format!("{} 超过 {secs} 秒没有结束", bin.display())));
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    };
    Ok((status.success(), to.join().unwrap_or_default(), te.join().unwrap_or_default()))
}
