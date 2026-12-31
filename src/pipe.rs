mod platform;

use std::{
    io,
    os::windows::io::{AsRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0},
    Storage::FileSystem::ReadFile,
    System::Threading::{CreateMutexW, SetEvent, WaitForMultipleObjects},
};

use crate::protocol::{MAX_PACKET, Packet};
use platform::{Identity, Operation, milliseconds, own};

pub use platform::wide;

const MAX_WORKERS: usize = 48;
const IO_GRACE: Duration = Duration::from_secs(3);

pub struct Reply {
    event: OwnedHandle,
    response: Mutex<Option<Packet>>,
    alive: AtomicBool,
}

impl Reply {
    fn new() -> io::Result<Self> {
        Ok(Self {
            event: platform::event()?,
            response: Mutex::new(None),
            alive: AtomicBool::new(true),
        })
    }

    pub fn alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    pub fn send(&self, response: Packet) {
        *self.response.lock().unwrap() = Some(response);
        unsafe {
            SetEvent(self.event.as_raw_handle());
        }
    }
}

pub enum Notice {
    Request(u64, Packet, Arc<Reply>),
    Gone(u64),
    ListenerFailed(io::Error),
}

pub fn single_instance() -> io::Result<Option<OwnedHandle>> {
    let identity = Identity::current()?;
    let name = wide(format!(r"Local\{}", identity.name));
    let handle = own(unsafe { CreateMutexW(null(), 0, name.as_ptr()) })?;
    Ok((unsafe { GetLastError() } != ERROR_ALREADY_EXISTS).then_some(handle))
}

pub fn exchange(packet: &Packet) -> io::Result<Packet> {
    let handle = Identity::current()?.connect()?;
    write_packet(&handle, packet, Instant::now() + IO_GRACE)?;
    let answer = read_packet(
        &handle,
        Instant::now() + Duration::from_secs(packet.timeout_seconds()),
    )?;
    let _ = platform::write(&handle, &[1], Instant::now() + IO_GRACE);
    Ok(answer)
}

pub fn listen(notify: impl Fn(Notice) + Send + Sync + 'static) -> io::Result<()> {
    let identity = Identity::current()?;
    let first = identity.listen(true)?;
    let notify = Arc::new(notify);
    thread::Builder::new()
        .name("y-pipe".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            let workers = Arc::new(AtomicUsize::new(0));
            let sequence = AtomicU64::new(1);
            let mut listener = first;
            loop {
                if let Err(error) = platform::accept(&listener) {
                    // A client can close between CreateFile and ConnectNamedPipe.
                    if error.raw_os_error()
                        != Some(windows_sys::Win32::Foundation::ERROR_NO_DATA as i32)
                    {
                        notify(Notice::ListenerFailed(error));
                        break;
                    }
                    match identity.listen(false) {
                        Ok(next) => {
                            listener = next;
                            continue;
                        }
                        Err(error) => {
                            notify(Notice::ListenerFailed(error));
                            break;
                        }
                    }
                }
                let next = match identity.listen(false) {
                    Ok(next) => next,
                    Err(error) => {
                        notify(Notice::ListenerFailed(error));
                        break;
                    }
                };
                let connected = std::mem::replace(&mut listener, next);
                let previous = workers.fetch_add(1, Ordering::Relaxed);
                if previous >= MAX_WORKERS {
                    workers.fetch_sub(1, Ordering::Relaxed);
                    continue;
                }
                let count = workers.clone();
                let deliver = notify.clone();
                let id = sequence.fetch_add(1, Ordering::Relaxed);
                if thread::Builder::new()
                    .name("y-request".into())
                    .stack_size(512 * 1024)
                    .spawn(move || {
                        let _ = serve(connected, id, &*deliver);
                        count.fetch_sub(1, Ordering::Relaxed);
                    })
                    .is_err()
                {
                    workers.fetch_sub(1, Ordering::Relaxed);
                }
            }
        })?;
    Ok(())
}

fn serve(handle: OwnedHandle, id: u64, notify: &impl Fn(Notice)) -> io::Result<()> {
    let packet = read_packet(&handle, Instant::now() + IO_GRACE)?;
    let deadline = Instant::now() + Duration::from_secs(packet.timeout_seconds());
    let mut ack = [0];
    let mut peer = Operation::new(&handle)?;
    if !peer.start(|handle, state| unsafe {
        ReadFile(handle, ack.as_mut_ptr(), 1, null_mut(), state)
    })? {
        return Ok(());
    }

    let reply = Arc::new(Reply::new()?);
    notify(Notice::Request(id, packet, reply.clone()));
    let handles = [peer.signal(), reply.event.as_raw_handle()];
    let ready = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, milliseconds(deadline)) };
    if ready != WAIT_OBJECT_0 + 1 {
        reply.alive.store(false, Ordering::Release);
        notify(Notice::Gone(id));
        return Ok(());
    }

    let answer = reply.response.lock().unwrap().take().unwrap_or_default();
    write_packet(&handle, &answer, Instant::now() + IO_GRACE)?;
    // A close before the client reads the frame can discard buffered data.
    let _ = peer.finish(1500);
    Ok(())
}

fn read_packet(handle: &OwnedHandle, deadline: Instant) -> io::Result<Packet> {
    let mut header = [0; 4];
    platform::read_exact(handle, &mut header, deadline)?;
    let length = u32::from_le_bytes(header) as usize;
    if length == 0 || length > MAX_PACKET {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid Y packet length",
        ));
    }
    let mut bytes = vec![0; length];
    platform::read_exact(handle, &mut bytes, deadline)?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn write_packet(handle: &OwnedHandle, packet: &Packet, deadline: Instant) -> io::Result<()> {
    let mut buffer = vec![0; 4];
    serde_json::to_writer(&mut buffer, packet)?;
    let length = buffer.len() - 4;
    if length > MAX_PACKET {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Y packet is too large",
        ));
    }
    buffer[..4].copy_from_slice(&(length as u32).to_le_bytes());
    platform::write(handle, &buffer, deadline)
}
