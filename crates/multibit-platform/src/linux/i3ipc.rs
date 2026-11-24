//! The i3/sway IPC wire format: `i3-ipc` magic, little/native-endian u32 length and type,
//! then the payload. Used for both requests and replies.

use super::common::{backend_err, IPC_TIMEOUT};
use crate::PlatformError;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;

pub(super) const MAGIC: &[u8; 6] = b"i3-ipc";
pub(super) const HEADER_LEN: usize = 14;
pub(super) const RUN_COMMAND: u32 = 0;
pub(super) const GET_TREE: u32 = 4;
const MAX_PAYLOAD: usize = 64 * 1024 * 1024;

pub(super) fn encode(message_type: u32, payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(HEADER_LEN + payload.len());
    frame.extend_from_slice(MAGIC);
    frame.extend_from_slice(&(payload.len() as u32).to_ne_bytes());
    frame.extend_from_slice(&message_type.to_ne_bytes());
    frame.extend_from_slice(payload);
    frame
}

/// `(payload length, message type)` from a header.
pub(super) fn decode_header(header: &[u8; HEADER_LEN]) -> Result<(usize, u32), PlatformError> {
    if &header[..6] != MAGIC {
        return Err(PlatformError::Backend(
            "sway IPC reply has a bad magic string".into(),
        ));
    }
    let length = u32::from_ne_bytes([header[6], header[7], header[8], header[9]]) as usize;
    let kind = u32::from_ne_bytes([header[10], header[11], header[12], header[13]]);
    if length > MAX_PAYLOAD {
        return Err(PlatformError::Backend(format!(
            "sway IPC reply of {length} bytes exceeds the limit"
        )));
    }
    Ok((length, kind))
}

/// Send one request on `stream` and read its reply payload.
pub(super) fn exchange<S: Read + Write>(
    stream: &mut S,
    message_type: u32,
    payload: &[u8],
) -> Result<Vec<u8>, PlatformError> {
    stream
        .write_all(&encode(message_type, payload))
        .map_err(|e| backend_err("sending sway IPC request", e))?;
    let mut header = [0u8; HEADER_LEN];
    stream
        .read_exact(&mut header)
        .map_err(|e| backend_err("reading sway IPC reply header", e))?;
    let (length, kind) = decode_header(&header)?;
    if kind != message_type {
        return Err(PlatformError::Backend(format!(
            "sway IPC replied with type {kind} to a type {message_type} request"
        )));
    }
    let mut body = vec![0u8; length];
    stream
        .read_exact(&mut body)
        .map_err(|e| backend_err("reading sway IPC reply", e))?;
    Ok(body)
}

/// One request over a fresh connection to `socket`.
pub(super) fn request(
    socket: &Path,
    message_type: u32,
    payload: &[u8],
) -> Result<Vec<u8>, PlatformError> {
    let mut stream = UnixStream::connect(socket)
        .map_err(|e| backend_err(&format!("connecting to {}", socket.display()), e))?;
    stream
        .set_read_timeout(Some(IPC_TIMEOUT))
        .and_then(|()| stream.set_write_timeout(Some(IPC_TIMEOUT)))
        .map_err(|e| backend_err("configuring the sway IPC socket", e))?;
    exchange(&mut stream, message_type, payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_layout() {
        let frame = encode(4, b"{}");
        assert_eq!(&frame[..6], b"i3-ipc");
        assert_eq!(&frame[6..10], &2u32.to_ne_bytes());
        assert_eq!(&frame[10..14], &4u32.to_ne_bytes());
        assert_eq!(&frame[14..], b"{}");
    }

    #[test]
    fn header_roundtrip_and_validation() {
        let frame = encode(RUN_COMMAND, b"nop");
        let mut header = [0u8; HEADER_LEN];
        header.copy_from_slice(&frame[..HEADER_LEN]);
        assert_eq!(decode_header(&header).unwrap(), (3, RUN_COMMAND));

        header[0] = b'x';
        assert!(decode_header(&header).is_err());

        let mut big = [0u8; HEADER_LEN];
        big[..6].copy_from_slice(MAGIC);
        big[6..10].copy_from_slice(&u32::MAX.to_ne_bytes());
        assert!(decode_header(&big).is_err());
    }

    #[test]
    fn exchange_over_a_socket_pair() {
        let (mut client, mut server) = UnixStream::pair().unwrap();
        let handle = std::thread::spawn(move || {
            let mut header = [0u8; HEADER_LEN];
            server.read_exact(&mut header).unwrap();
            let (len, kind) = decode_header(&header).unwrap();
            let mut body = vec![0u8; len];
            server.read_exact(&mut body).unwrap();
            assert_eq!(kind, GET_TREE);
            assert_eq!(body, b"hello");
            server.write_all(&encode(kind, b"reply")).unwrap();
        });
        let reply = exchange(&mut client, GET_TREE, b"hello").unwrap();
        assert_eq!(reply, b"reply");
        handle.join().unwrap();
    }

    #[test]
    fn mismatched_reply_type_is_an_error() {
        let (mut client, mut server) = UnixStream::pair().unwrap();
        let handle = std::thread::spawn(move || {
            let mut buf = [0u8; HEADER_LEN + 1];
            server.read_exact(&mut buf).unwrap();
            server.write_all(&encode(99, b"")).unwrap();
        });
        assert!(exchange(&mut client, RUN_COMMAND, b"x").is_err());
        handle.join().unwrap();
    }

    #[test]
    fn truncated_reply_is_an_error() {
        let (mut client, mut server) = UnixStream::pair().unwrap();
        let handle = std::thread::spawn(move || {
            let mut buf = [0u8; HEADER_LEN + 1];
            server.read_exact(&mut buf).unwrap();
            let mut frame = encode(RUN_COMMAND, b"0123456789");
            frame.truncate(HEADER_LEN + 3);
            server.write_all(&frame).unwrap();
        });
        assert!(exchange(&mut client, RUN_COMMAND, b"x").is_err());
        handle.join().unwrap();
    }
}
