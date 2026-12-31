use std::{
    ffi::{OsStr, c_void},
    io,
    mem::{size_of, zeroed},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    ptr::{null, null_mut},
    time::{Duration, Instant},
};

use windows_sys::Win32::{
    Foundation::*,
    Security::{self, Authorization::*},
    Storage::FileSystem::*,
    System::{IO::*, Pipes::*, RemoteDesktop::ProcessIdToSessionId, Threading::*},
};

pub fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref()
        .encode_wide()
        .map(|unit| if unit == 0 { 0xFFFD } else { unit })
        .chain([0])
        .collect()
}

pub fn own(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // The Win32 constructors used here transfer the live handle to the caller.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

struct Local(*mut c_void);

impl Drop for Local {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}

fn sid_string(sid: Security::PSID) -> io::Result<String> {
    let mut text = null_mut();
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let text = Local(text.cast());
    let ptr = text.0.cast::<u16>();
    let mut len = 0;
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
        Ok(String::from_utf16_lossy(std::slice::from_raw_parts(
            ptr, len,
        )))
    }
}

pub struct Identity {
    pub name: String,
    pub pipe: Vec<u16>,
    sid: String,
}

impl Identity {
    pub fn current() -> io::Result<Self> {
        let mut token = null_mut();
        if unsafe { OpenProcessToken(GetCurrentProcess(), Security::TOKEN_QUERY, &mut token) } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let token = own(token)?;
        let mut size = 0;
        let token = token.as_raw_handle();
        unsafe {
            Security::GetTokenInformation(token, Security::TokenUser, null_mut(), 0, &mut size);
        }
        if size < size_of::<Security::TOKEN_USER>() as u32 {
            return Err(io::Error::last_os_error());
        }
        let mut storage = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
        if unsafe {
            Security::GetTokenInformation(
                token,
                Security::TokenUser,
                storage.as_mut_ptr().cast(),
                size,
                &mut size,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let user = unsafe { &*storage.as_ptr().cast::<Security::TOKEN_USER>() };
        let sid = sid_string(user.User.Sid)?;
        let mut session = 0;
        if unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let name = format!("Y.Desktop.{sid}.{session}");
        let pipe = wide(format!(r"\\.\pipe\{name}"));
        Ok(Self { name, pipe, sid })
    }

    pub fn verify_owner(&self, handle: HANDLE) -> io::Result<()> {
        let mut owner = null_mut();
        let mut descriptor = null_mut();
        let code = unsafe {
            GetSecurityInfo(
                handle,
                SE_KERNEL_OBJECT,
                Security::OWNER_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                null_mut(),
                null_mut(),
                &mut descriptor,
            )
        };
        let _descriptor = Local(descriptor);
        if code != 0 {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
        if sid_string(owner)? != self.sid {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Y pipe belongs to another user",
            ));
        }
        Ok(())
    }

    pub fn listen(&self, first: bool) -> io::Result<OwnedHandle> {
        let sddl = wide(format!("O:{sid}D:P(A;;GA;;;{sid})", sid = self.sid));
        let mut descriptor = null_mut();
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &mut descriptor,
                null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let descriptor = Local(descriptor);
        let security = Security::SECURITY_ATTRIBUTES {
            nLength: size_of::<Security::SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        };
        let flags = if first {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            0
        };
        own(unsafe {
            CreateNamedPipeW(
                self.pipe.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | flags,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                64,
                4096,
                4096,
                350,
                &security,
            )
        })
    }

    pub fn connect(&self) -> io::Result<OwnedHandle> {
        let deadline = Instant::now() + Duration::from_millis(350);
        loop {
            let handle = unsafe {
                CreateFileW(
                    self.pipe.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE | READ_CONTROL,
                    0,
                    null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    null_mut(),
                )
            };
            match own(handle) {
                Ok(handle) => {
                    self.verify_owner(handle.as_raw_handle())?;
                    return Ok(handle);
                }
                Err(error)
                    if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
                        && deadline > Instant::now() =>
                {
                    if unsafe { WaitNamedPipeW(self.pipe.as_ptr(), milliseconds(deadline)) } == 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Err(error) => return Err(error),
            }
        }
    }
}

pub fn milliseconds(deadline: Instant) -> u32 {
    deadline
        .saturating_duration_since(Instant::now())
        .as_millis()
        .min((u32::MAX - 2) as u128) as u32
        + 1
}

pub fn event() -> io::Result<OwnedHandle> {
    own(unsafe { CreateEventW(null(), 1, 0, null()) })
}

pub struct Operation<'a> {
    handle: &'a OwnedHandle,
    event: OwnedHandle,
    raw: Box<OVERLAPPED>,
    pending: bool,
}

impl<'a> Operation<'a> {
    pub fn new(handle: &'a OwnedHandle) -> io::Result<Self> {
        let event = event()?;
        let raw = Box::new(OVERLAPPED {
            hEvent: event.as_raw_handle(),
            ..unsafe { zeroed() }
        });
        Ok(Self {
            handle,
            event,
            raw,
            pending: false,
        })
    }

    pub fn signal(&self) -> HANDLE {
        self.event.as_raw_handle()
    }

    pub fn start(&mut self, run: impl FnOnce(HANDLE, *mut OVERLAPPED) -> i32) -> io::Result<bool> {
        if run(self.handle.as_raw_handle(), &mut *self.raw) != 0 {
            return Ok(false);
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
            return Err(error);
        }
        self.pending = true;
        Ok(true)
    }

    pub fn finish(&mut self, timeout: u32) -> io::Result<u32> {
        if self.pending {
            match unsafe { WaitForSingleObject(self.signal(), timeout) } {
                WAIT_OBJECT_0 => self.pending = false,
                WAIT_TIMEOUT => return Err(io::ErrorKind::TimedOut.into()),
                _ => return Err(io::Error::last_os_error()),
            }
        }
        let mut transferred = 0;
        if unsafe {
            GetOverlappedResult(self.handle.as_raw_handle(), &*self.raw, &mut transferred, 0)
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(transferred)
    }
}

impl Drop for Operation<'_> {
    fn drop(&mut self) {
        if self.pending {
            // Cancel and drain before releasing the OVERLAPPED or its caller's buffer.
            unsafe {
                CancelIoEx(self.handle.as_raw_handle(), &*self.raw);
                GetOverlappedResult(self.handle.as_raw_handle(), &*self.raw, &mut 0, 1);
            }
        }
    }
}

pub fn accept(handle: &OwnedHandle) -> io::Result<()> {
    let mut operation = Operation::new(handle)?;
    match operation.start(|handle, state| unsafe { ConnectNamedPipe(handle, state) }) {
        Ok(false) => Ok(()),
        Ok(true) => operation.finish(INFINITE).map(|_| ()),
        Err(error) if error.raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32) => Ok(()),
        Err(error) => Err(error),
    }
}

pub fn read_exact(
    handle: &OwnedHandle,
    mut buffer: &mut [u8],
    deadline: Instant,
) -> io::Result<()> {
    while !buffer.is_empty() {
        let mut operation = Operation::new(handle)?;
        operation.start(|handle, state| unsafe {
            ReadFile(
                handle,
                buffer.as_mut_ptr(),
                buffer.len() as u32,
                null_mut(),
                state,
            )
        })?;
        let count = operation.finish(milliseconds(deadline))? as usize;
        if count == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        buffer = &mut buffer[count..];
    }
    Ok(())
}

pub fn write(handle: &OwnedHandle, buffer: &[u8], deadline: Instant) -> io::Result<()> {
    let mut operation = Operation::new(handle)?;
    operation.start(|handle, state| unsafe {
        WriteFile(
            handle,
            buffer.as_ptr(),
            buffer.len() as u32,
            null_mut(),
            state,
        )
    })?;
    if operation.finish(milliseconds(deadline))? as usize != buffer.len() {
        return Err(io::ErrorKind::WriteZero.into());
    }
    Ok(())
}
