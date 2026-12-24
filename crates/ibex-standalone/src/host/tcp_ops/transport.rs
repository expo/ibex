//! @ref LLP 0019.003#51-duplex-tcp — one reader and one writer share each socket.
use super::*;

// A short read has emptied the socket. Report that to the reactor, as Tokio
// does for its own `AsyncRead`, so the next poll waits for an event instead of
// asking the kernel again. `try_io` clears only the readiness it saw before
// the read, so bytes that arrive meanwhile still wake the task.
macro_rules! read_ready {
    ($stream:expr, $buf:expr) => {{
        #[cfg(any(target_vendor = "apple", target_os = "linux", target_os = "android"))]
        {
            let mut read = None;
            let result = $stream.try_io(tokio::io::Interest::READABLE, || {
                // SAFETY: recv only writes initialized bytes to the spare capacity.
                let spare = unsafe { $buf.unfilled_mut() };
                let room = spare.len();
                let n = SockRef::from(&**$stream).recv(spare)?;
                read = Some(n);
                if n > 0 && n < room { Err(io::ErrorKind::WouldBlock.into()) } else { Ok(()) }
            });
            if let Some(n) = read {
                // SAFETY: recv initialized the first n bytes.
                unsafe { $buf.assume_init(n) };
                $buf.advance(n);
                Ok(())
            } else {
                result
            }
        }
        #[cfg(not(any(target_vendor = "apple", target_os = "linux", target_os = "android")))]
        $stream.try_read_buf($buf).map(|_| ())
    }};
}

impl AsyncRead for Transport {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        loop {
            let result = match &*self {
                Self::Tcp(s) => {
                    ready!(s.poll_read_ready(cx))?;
                    read_ready!(s, buf)
                }
                #[cfg(unix)]
                Self::Unix(s) => {
                    ready!(s.poll_read_ready(cx))?;
                    read_ready!(s, buf)
                }
            };
            match result {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
                result => return Poll::Ready(result),
            }
        }
    }
}

impl AsyncWrite for Transport {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        loop {
            let result = match &*self {
                Self::Tcp(s) => {
                    ready!(s.poll_write_ready(cx))?;
                    s.try_write(buf)
                }
                #[cfg(unix)]
                Self::Unix(s) => {
                    ready!(s.poll_write_ready(cx))?;
                    s.try_write(buf)
                }
            };
            match result {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
                result => return Poll::Ready(result),
            }
        }
    }
    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let socket = match &*self {
            Self::Tcp(s) => SockRef::from(&**s),
            #[cfg(unix)]
            Self::Unix(s) => SockRef::from(&**s),
        };
        // @ref LLP 0019.003#51-duplex-tcp — a peer may fully disconnect after
        // EOF, before the automatic write half-close. Node finishes normally
        // on ENOTCONN here. Keep errors from actual writes observable.
        Poll::Ready(match socket.shutdown(Shutdown::Write) {
            Err(e) if e.kind() == io::ErrorKind::NotConnected => Ok(()),
            result => result,
        })
    }
}
