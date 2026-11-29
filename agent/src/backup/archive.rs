// SPDX-License-Identifier: AGPL-3.0-or-later
//! Bounded-memory backup encryption using RustCrypto's authenticated STREAM.
//!
//! The final record is mandatory. Header, record order and finality are
//! authenticated; a shortened download must never look like a valid backup.
use std::io::{self, Read, Write};

use chacha20poly1305::{aead::{stream::{DecryptorBE32, EncryptorBE32}, Payload}, XChaCha20Poly1305};

const MAGIC: &[u8; 8] = b"FURY-BK1";
const HEADER: usize = 8 + 16 + 19;
const CHUNK: usize = 1024 * 1024;
const TAG: usize = 16;
const LAST: u32 = 1 << 31;

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "backup.invalidArchive")
}

pub struct Sealer<W: Write> {
    output: W,
    cipher: Option<EncryptorBE32<XChaCha20Poly1305>>,
    header: [u8; HEADER],
    buffer: Vec<u8>,
}

impl<W: Write> Sealer<W> {
    pub fn new(mut output: W, salt: [u8; 16], key: &[u8; 32]) -> io::Result<Self> {
        let nonce: [u8; 19] = rand::random();
        let mut header = [0; HEADER];
        header[..8].copy_from_slice(MAGIC);
        header[8..24].copy_from_slice(&salt);
        header[24..].copy_from_slice(&nonce);
        output.write_all(&header)?;
        Ok(Self { output, cipher: Some(EncryptorBE32::new(key.into(), (&nonce).into())), header,
            buffer: Vec::with_capacity(CHUNK) })
    }

    fn next(&mut self) -> io::Result<()> {
        let payload = Payload { msg: &self.buffer, aad: &self.header };
        let sealed = self.cipher.as_mut().ok_or_else(invalid)?.encrypt_next(payload).map_err(|_| invalid())?;
        self.output.write_all(&(sealed.len() as u32).to_be_bytes())?;
        self.output.write_all(&sealed)?;
        self.buffer.clear();
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<W> {
        let payload = Payload { msg: &self.buffer, aad: &self.header };
        let sealed = self.cipher.take().ok_or_else(invalid)?.encrypt_last(payload).map_err(|_| invalid())?;
        self.output.write_all(&((sealed.len() as u32) | LAST).to_be_bytes())?;
        self.output.write_all(&sealed)?;
        self.output.flush()?;
        Ok(self.output)
    }
}

impl<W: Write> Write for Sealer<W> {
    fn write(&mut self, mut bytes: &[u8]) -> io::Result<usize> {
        let length = bytes.len();
        while !bytes.is_empty() {
            let take = (CHUNK - self.buffer.len()).min(bytes.len());
            self.buffer.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
            if self.buffer.len() == CHUNK { self.next()?; }
        }
        Ok(length)
    }

    fn flush(&mut self) -> io::Result<()> {
        // A compressor's flush is not the authenticated end of the snapshot.
        self.output.flush()
    }
}

pub struct Opener<R: Read> {
    input: R,
    cipher: Option<DecryptorBE32<XChaCha20Poly1305>>,
    header: [u8; HEADER],
    plain: std::io::Cursor<Vec<u8>>,
    final_seen: bool,
}

impl<R: Read> Opener<R> {
    pub fn new(input: R, password: &str) -> anyhow::Result<Self> {
        let mut input = input;
        let header = Self::header(&mut input)?;
        let key = fury_shared::keys::user_key(password, &header[8..24])?;
        Ok(Self::from_header(input, header, &key))
    }

    pub fn with_key(mut input: R, salt: &[u8; 16], key: &[u8; 32]) -> io::Result<Self> {
        let header = Self::header(&mut input)?;
        if &header[8..24] != salt { return Err(invalid()); }
        Ok(Self::from_header(input, header, key))
    }

    fn header(input: &mut R) -> io::Result<[u8; HEADER]> {
        let mut header = [0; HEADER];
        input.read_exact(&mut header)?;
        if &header[..8] != MAGIC { return Err(invalid()); }
        Ok(header)
    }

    fn from_header(input: R, header: [u8; HEADER], key: &[u8; 32]) -> Self {
        let cipher = DecryptorBE32::new(key.into(), header[24..].into());
        Self { input, cipher: Some(cipher), header, plain: io::Cursor::new(Vec::new()), final_seen: false }
    }

    fn next(&mut self) -> io::Result<()> {
        let mut length = [0; 4];
        self.input.read_exact(&mut length)?;
        let length = u32::from_be_bytes(length);
        let last = length & LAST != 0;
        let length = (length & !LAST) as usize;
        if !(TAG..=CHUNK + TAG).contains(&length) || (!last && length != CHUNK + TAG) {
            return Err(invalid());
        }
        let mut body = vec![0; length];
        self.input.read_exact(&mut body)?;
        let payload = Payload { msg: &body, aad: &self.header };
        let opened = if last {
            self.cipher.take().ok_or_else(invalid)?.decrypt_last(payload)
        } else {
            self.cipher.as_mut().ok_or_else(invalid)?.decrypt_next(payload)
        }.map_err(|_| invalid())?;
        if last {
            let mut extra = [0];
            if self.input.read(&mut extra)? != 0 { return Err(invalid()); }
            self.final_seen = true;
        }
        self.plain = io::Cursor::new(opened);
        Ok(())
    }
}

impl<R: Read> Read for Opener<R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if bytes.is_empty() { return Ok(0); }
        loop {
            let read = self.plain.read(bytes)?;
            if read != 0 || self.final_seen { return Ok(read); }
            self.next()?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const KEY: [u8; 32] = [29; 32];
    const SALT: [u8; 16] = [17; 16];

    fn seal(bytes: &[u8]) -> Vec<u8> {
        let mut writer = Sealer::new(Vec::new(), SALT, &KEY).unwrap();
        for part in bytes.chunks(773) { writer.write_all(part).unwrap(); writer.flush().unwrap(); }
        writer.finish().unwrap()
    }

    fn open(bytes: &[u8], key: &[u8; 32]) -> io::Result<Vec<u8>> {
        let mut reader = Opener::with_key(bytes, &SALT, key)?;
        let mut out = Vec::new(); reader.read_to_end(&mut out)?; Ok(out)
    }

    #[test]
    fn empty_small_exact_and_many_record_backups_round_trip() {
        for size in [0, 19, CHUNK, CHUNK * 3 + 53] {
            let bytes: Vec<_> = (0..size).map(|i| (i % 251) as u8).collect();
            let sealed = seal(&bytes);
            assert_eq!(open(&sealed, &KEY).unwrap(), bytes);
            assert_ne!(sealed, seal(&bytes), "Each snapshot has a distinct STREAM nonce");
        }
    }

    #[test]
    fn a_wrong_key_or_changed_header_or_body_is_rejected() {
        let sealed = seal(b"private backup contents");
        assert!(open(&sealed, &[31; 32]).is_err());
        for at in [0, 8, 24, HEADER + 4, sealed.len() - 1] {
            let mut changed = sealed.clone(); changed[at] ^= 1;
            assert!(open(&changed, &KEY).is_err(), "changed byte {at}");
        }
        assert!(!sealed.windows(7).any(|part| part == b"private"));
    }

    #[test]
    fn truncation_extra_data_and_missing_final_authentication_are_rejected() {
        let sealed = seal(&vec![71; CHUNK + 11]);
        for length in [0, HEADER - 1, HEADER, HEADER + 4, HEADER + 4 + CHUNK + TAG, sealed.len() - 1] {
            assert!(open(&sealed[..length], &KEY).is_err(), "truncation at {length}");
        }
        let mut extra = sealed.clone(); extra.push(0);
        assert!(open(&extra, &KEY).is_err());
        let mut wrong_finality = sealed.clone(); wrong_finality[HEADER] |= 0x80;
        assert!(open(&wrong_finality, &KEY).is_err());
    }

    #[test]
    fn reordered_records_and_unbounded_record_lengths_are_rejected() {
        let sealed = seal(&vec![7; CHUNK * 2 + 3]);
        let record = 4 + CHUNK + TAG;
        let mut reordered = sealed[..HEADER].to_vec();
        reordered.extend_from_slice(&sealed[HEADER + record..HEADER + record * 2]);
        reordered.extend_from_slice(&sealed[HEADER..HEADER + record]);
        reordered.extend_from_slice(&sealed[HEADER + record * 2..]);
        assert!(open(&reordered, &KEY).is_err());
        let mut huge = sealed; huge[HEADER..HEADER + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(open(&huge, &KEY).is_err());
    }

    #[test]
    fn a_zero_length_read_does_not_consume_the_header_or_next_record() {
        let sealed = seal(b"retained");
        let mut reader = Opener::with_key(sealed.as_slice(), &SALT, &KEY).unwrap();
        assert_eq!(reader.read(&mut []).unwrap(), 0);
        let mut out = Vec::new(); reader.read_to_end(&mut out).unwrap();
        assert_eq!(out, b"retained");
    }
}
