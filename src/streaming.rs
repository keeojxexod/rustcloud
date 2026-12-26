//! Bounded-memory file input/output helpers.
//!
//! HTTP request and response bodies must not be collected when the payload can
//! be large. These helpers keep only a small I/O buffer in memory and use a
//! temporary file in the destination directory before replacing the target.
use std::io;
use std::path::{Path, PathBuf};

use axum::body::{Body, Bytes};
use futures_util::{Stream, StreamExt};
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;

const IO_BUFFER_SIZE: usize = 64 * 1024;

/// Wrap a file and an exact byte length as an HTTP response body.
/// The file is read lazily as the client consumes the response.
pub(crate) fn file_body(file: tokio::fs::File, length: u64) -> Body {
    Body::from_stream(ReaderStream::with_capacity(
        tokio::io::AsyncReadExt::take(file, length),
        IO_BUFFER_SIZE,
    ))
}

fn temporary_path(target: &Path, purpose: &str) -> io::Result<PathBuf> {
    let name = target
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "target has no file name"))?;
    Ok(target.with_file_name(format!(
        ".{name}.{purpose}.{}.tmp",
        rand::random::<u64>()
    )))
}

async fn create_temporary_file(target: &Path, purpose: &str) -> io::Result<(PathBuf, tokio::fs::File)> {
    for _ in 0..4 {
        let path = temporary_path(target, purpose)?;
        match tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .await
        {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not allocate a temporary file",
    ))
}

/// Replace `target` with `temporary`, retaining the old file if replacement
/// fails. Windows does not replace an existing file with rename directly, so
/// the old file is moved to a backup and restored on failure.
async fn replace_file(temporary: &Path, target: &Path) -> io::Result<()> {
    if target.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "target is a directory",
        ));
    }
    match tokio::fs::rename(temporary, target).await {
        Ok(()) => Ok(()),
        Err(first_error) => {
            if !target.exists() {
                return Err(first_error);
            }
            let backup = temporary_path(target, "backup")?;
            if let Err(error) = tokio::fs::rename(target, &backup).await {
                return Err(error);
            }
            match tokio::fs::rename(temporary, target).await {
                Ok(()) => {
                    let _ = tokio::fs::remove_file(backup).await;
                    Ok(())
                }
                Err(second_error) => {
                    let _ = tokio::fs::rename(&backup, target).await;
                    let _ = tokio::fs::remove_file(temporary).await;
                    Err(second_error)
                }
            }
        }
    }
}

async fn finish_temporary(
    result: io::Result<u64>,
    temporary: &Path,
    target: &Path,
    file: tokio::fs::File,
) -> io::Result<u64> {
    drop(file);
    match result {
        Ok(written) => match replace_file(temporary, target).await {
            Ok(()) => Ok(written),
            Err(error) => {
                let _ = tokio::fs::remove_file(temporary).await;
                Err(error)
            }
        },
        Err(error) => {
            let _ = tokio::fs::remove_file(temporary).await;
            Err(error)
        }
    }
}

/// Stream an HTTP request body to `target` without collecting it in memory.
/// The destination is replaced only after the complete body was written.
pub(crate) async fn store_body(body: Body, target: &Path) -> io::Result<u64> {
    let (temporary, file) = create_temporary_file(target, "upload").await?;
    let mut writer = tokio::io::BufWriter::with_capacity(256 * 1024, file);
    let mut stream = body.into_data_stream();
    let mut written = 0u64;
    let result = async {
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
            writer.write_all(&chunk).await?;
            written += chunk.len() as u64;
        }
        writer.flush().await?;
        Ok(written)
    }
    .await;
    let file = writer.into_inner();
    finish_temporary(result, &temporary, target, file).await
}

/// Concatenate files into `target` using bounded buffers. The destination is
/// replaced only after every input file has been copied successfully.
pub(crate) async fn assemble_files(chunks: &[PathBuf], target: &Path) -> io::Result<u64> {
    let (temporary, file) = create_temporary_file(target, "assemble").await?;
    drop(file);
    let chunks_owned = chunks.to_vec();
    let temp_clone = temporary.clone();
    let copy_res = tokio::task::spawn_blocking(move || -> io::Result<u64> {
        use std::io::{Read, Write};
        let out_file = std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&temp_clone)?;
        let mut writer = std::io::BufWriter::with_capacity(1024 * 1024, out_file);
        let mut buf = vec![0u8; 1024 * 1024];
        let mut total = 0u64;
        for chunk in &chunks_owned {
            let meta = std::fs::symlink_metadata(chunk)?;
            if !meta.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "chunk is not a regular file",
                ));
            }
            let mut input = std::fs::File::open(chunk)?;
            loop {
                let n = input.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                writer.write_all(&buf[..n])?;
                total += n as u64;
            }
        }
        writer.flush()?;
        Ok(total)
    })
    .await
    .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;

    match copy_res {
        Ok(total) => match replace_file(&temporary, target).await {
            Ok(()) => Ok(total),
            Err(error) => {
                let _ = tokio::fs::remove_file(&temporary).await;
                Err(error)
            }
        },
        Err(error) => {
            let _ = tokio::fs::remove_file(&temporary).await;
            Err(error)
        }
    }
}

/// A response stream which removes its temporary archive when the response is
/// dropped, including when a client disconnects before consuming it fully.
struct TempFileStream {
    inner: Option<std::pin::Pin<Box<ReaderStream<tokio::io::Take<tokio::fs::File>>>>>,
    path: PathBuf,
}

impl Stream for TempFileStream {
    type Item = io::Result<Bytes>;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.inner
            .as_mut()
            .expect("temporary response stream polled after completion")
            .as_mut()
            .poll_next(cx)
    }
}

impl Drop for TempFileStream {
    fn drop(&mut self) {
        // Close the file before removing it; this matters on Windows.
        self.inner.take();
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Wrap a temporary file as a response body and delete it on stream drop.
pub(crate) fn file_body_with_cleanup(
    file: tokio::fs::File,
    length: u64,
    cleanup: PathBuf,
) -> Body {
    let inner = Box::pin(ReaderStream::with_capacity(
        tokio::io::AsyncReadExt::take(file, length),
        IO_BUFFER_SIZE,
    ));
    Body::from_stream(TempFileStream {
        inner: Some(inner),
        path: cleanup,
    })
}

const fn make_crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut bit = 0;
        while bit < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            bit += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

const CRC_TABLE: [u32; 256] = make_crc_table();

fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    for &byte in data {
        crc = CRC_TABLE[((crc ^ byte as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc
}

fn zip_u32(value: u64, what: &str) -> io::Result<u32> {
    u32::try_from(value).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("ZIP {what} exceeds the 4 GiB limit"),
        )
    })
}

fn zip_write<W: std::io::Write>(
    out: &mut W,
    bytes: &[u8],
    offset: &mut u64,
) -> io::Result<()> {
    std::io::Write::write_all(out, bytes)?;
    *offset += bytes.len() as u64;
    Ok(())
}

struct ZipCentralEntry {
    name: Vec<u8>,
    crc: u32,
    size: u32,
    offset: u32,
}

fn write_zip_file<W: std::io::Write>(
    out: &mut W,
    full: &Path,
    archive_name: &str,
    offset: &mut u64,
    central: &mut Vec<ZipCentralEntry>,
    count: &mut u16,
) -> io::Result<()> {
    use std::io::Read;

    if *count == u16::MAX {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "ZIP supports at most 65535 entries",
        ));
    }
    let name = archive_name.replace('\\', "/").into_bytes();
    let name_len = u16::try_from(name.len()).map_err(|_| {
        io::Error::new(io::ErrorKind::InvalidInput, "ZIP entry name is too long")
    })?;
    let entry_offset = zip_u32(*offset, "offset")?;
    // Bit 3 tells readers that CRC and sizes follow in a data descriptor, so
    // the source file never has to be read into memory before the header.
    let mut header = Vec::with_capacity(30 + name.len());
    header.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
    header.extend_from_slice(&20u16.to_le_bytes());
    header.extend_from_slice(&0x0008u16.to_le_bytes());
    header.extend_from_slice(&0u16.to_le_bytes());
    header.extend_from_slice(&0u16.to_le_bytes());
    header.extend_from_slice(&0u16.to_le_bytes());
    header.extend_from_slice(&0u32.to_le_bytes());
    header.extend_from_slice(&0u32.to_le_bytes());
    header.extend_from_slice(&0u32.to_le_bytes());
    header.extend_from_slice(&name_len.to_le_bytes());
    header.extend_from_slice(&0u16.to_le_bytes());
    header.extend_from_slice(&name);
    zip_write(out, &header, offset)?;

    let mut input = std::fs::File::open(full)?;
    let mut buffer = [0u8; IO_BUFFER_SIZE];
    let mut crc = 0xFFFF_FFFFu32;
    let mut size = 0u64;
    loop {
        let read = input.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        let data = &buffer[..read];
        crc = crc32_update(crc, data);
        size += read as u64;
        zip_write(out, data, offset)?;
    }
    let size = zip_u32(size, "file size")?;
    let crc = !crc;
    let mut descriptor = Vec::with_capacity(16);
    descriptor.extend_from_slice(&0x0807_4b50u32.to_le_bytes());
    descriptor.extend_from_slice(&crc.to_le_bytes());
    descriptor.extend_from_slice(&size.to_le_bytes());
    descriptor.extend_from_slice(&size.to_le_bytes());
    zip_write(out, &descriptor, offset)?;
    central.push(ZipCentralEntry {
        name,
        crc,
        size,
        offset: entry_offset,
    });
    *count += 1;
    Ok(())
}

fn write_zip_entry<W: std::io::Write>(
    out: &mut W,
    full: &Path,
    archive_name: &str,
    offset: &mut u64,
    central: &mut Vec<ZipCentralEntry>,
    count: &mut u16,
) -> io::Result<()> {
    let metadata = std::fs::symlink_metadata(full)?;
    if metadata.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "symlink entries are not allowed in archives",
        ));
    }
    if metadata.is_dir() {
        for entry in std::fs::read_dir(full)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            write_zip_entry(
                out,
                &entry.path(),
                &format!("{archive_name}/{name}"),
                offset,
                central,
                count,
            )?;
        }
    } else if metadata.is_file() {
        write_zip_file(out, full, archive_name, offset, central, count)?;
    } else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unsupported file type",
        ));
    }
    Ok(())
}

fn write_zip<W: std::io::Write>(
    out: &mut W,
    items: &[(PathBuf, String)],
) -> io::Result<u64> {
    let mut offset = 0u64;
    let mut central = Vec::new();
    let mut count = 0u16;
    for (full, archive_name) in items {
        write_zip_entry(
            out,
            full,
            archive_name,
            &mut offset,
            &mut central,
            &mut count,
        )?;
    }

    let central_offset = zip_u32(offset, "central directory offset")?;
    let mut central_bytes = Vec::new();
    for entry in &central {
        let mut header = Vec::with_capacity(46 + entry.name.len());
        header.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        header.extend_from_slice(&20u16.to_le_bytes());
        header.extend_from_slice(&20u16.to_le_bytes());
        header.extend_from_slice(&0x0008u16.to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes());
        header.extend_from_slice(&entry.crc.to_le_bytes());
        header.extend_from_slice(&entry.size.to_le_bytes());
        header.extend_from_slice(&entry.size.to_le_bytes());
        header.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes()); // extra field length
        header.extend_from_slice(&0u16.to_le_bytes()); // comment length
        header.extend_from_slice(&0u16.to_le_bytes()); // disk number
        header.extend_from_slice(&0u16.to_le_bytes()); // internal attributes
        header.extend_from_slice(&0u32.to_le_bytes()); // external attributes
        header.extend_from_slice(&entry.offset.to_le_bytes());
        header.extend_from_slice(&entry.name);
        central_bytes.extend_from_slice(&header);
    }
    let central_size = zip_u32(central_bytes.len() as u64, "central directory size")?;
    zip_write(out, &central_bytes, &mut offset)?;
    let mut end = Vec::with_capacity(22);
    end.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    end.extend_from_slice(&0u16.to_le_bytes());
    end.extend_from_slice(&0u16.to_le_bytes());
    end.extend_from_slice(&count.to_le_bytes());
    end.extend_from_slice(&count.to_le_bytes());
    end.extend_from_slice(&central_size.to_le_bytes());
    end.extend_from_slice(&central_offset.to_le_bytes());
    end.extend_from_slice(&0u16.to_le_bytes());
    zip_write(out, &end, &mut offset)?;
    Ok(offset)
}

struct DuplexSyncWriter {
    inner: tokio::io::DuplexStream,
    handle: tokio::runtime::Handle,
}

impl std::io::Write for DuplexSyncWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        use tokio::io::AsyncWriteExt;
        self.handle.block_on(self.inner.write(buf))
    }
    fn flush(&mut self) -> io::Result<()> {
        use tokio::io::AsyncWriteExt;
        self.handle.block_on(self.inner.flush())
    }
}

/// Stream a ZIP archive directly through a `tokio::io::duplex` pipe without writing
/// any temporary file to disk or buffering file contents in memory.
pub(crate) fn zip_stream_body(items: Vec<(PathBuf, String)>) -> Body {
    let (writer, reader) = tokio::io::duplex(256 * 1024);
    let handle = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let mut sync_writer = DuplexSyncWriter { inner: writer, handle };
        let _ = write_zip(&mut sync_writer, &items);
        let _ = std::io::Write::flush(&mut sync_writer);
    });
    Body::from_stream(ReaderStream::with_capacity(reader, 64 * 1024))
}

/// Build a ZIP archive on disk with bounded memory and return a response body.
/// The temporary archive is removed when the response stream is dropped.
pub(crate) async fn zip_body(
    items: Vec<(PathBuf, String)>,
    purpose: &str,
) -> io::Result<(Body, u64)> {
    let purpose = purpose.to_string();
    let (path, length) = tokio::task::spawn_blocking(move || {
        let path = std::env::temp_dir().join(format!(
            ".rustcloud-{purpose}-{}.zip",
            rand::random::<u64>()
        ));
        let result = (|| {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            let length = write_zip(&mut file, &items)?;
            std::io::Write::flush(&mut file)?;
            Ok::<(PathBuf, u64), io::Error>((path.clone(), length))
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&path);
        }
        result
    })
    .await
    .map_err(|error| io::Error::new(io::ErrorKind::Other, error))??;
    let file = match tokio::fs::File::open(&path).await {
        Ok(file) => file,
        Err(error) => {
            let _ = tokio::fs::remove_file(&path).await;
            return Err(error);
        }
    };
    Ok((file_body_with_cleanup(file, length, path), length))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncSeekExt;

    fn test_dir(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "rustcloud-stream-{name}-{}",
            rand::random::<u64>()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[tokio::test]
    async fn store_body_preserves_old_file_when_stream_fails() {
        let dir = test_dir("upload-error");
        let target = dir.join("file.txt");
        std::fs::write(&target, b"old").unwrap();
        let chunks = vec![
            Ok::<Bytes, io::Error>(Bytes::from_static(b"new")),
            Err(io::Error::new(io::ErrorKind::Other, "broken stream")),
        ];
        let body = Body::from_stream(futures_util::stream::iter(chunks));
        assert!(store_body(body, &target).await.is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"old");

        let body = Body::from_stream(futures_util::stream::iter(vec![Ok::<Bytes, io::Error>(
            Bytes::from_static(b"new"),
        )]));
        store_body(body, &target).await.unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn assemble_files_copies_chunks_in_order() {
        let dir = test_dir("assemble");
        let first = dir.join("00000001");
        let second = dir.join("00000002");
        std::fs::write(&first, b"first-").unwrap();
        std::fs::write(&second, b"second").unwrap();
        let target = dir.join("result.bin");
        assemble_files(&[first, second], &target).await.unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"first-second");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn file_body_reads_only_requested_length() {
        let dir = test_dir("download");
        let path = dir.join("file.bin");
        std::fs::write(&path, b"0123456789").unwrap();
        let mut file = tokio::fs::File::open(&path).await.unwrap();
        file.seek(std::io::SeekFrom::Start(2)).await.unwrap();
        let body = file_body(file, 4);
        let bytes = axum::body::to_bytes(body, 100).await.unwrap();
        assert_eq!(&bytes[..], b"2345");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn zip_body_writes_archive_without_buffering_file_contents() {
        let dir = test_dir("zip");
        std::fs::write(dir.join("hello.txt"), b"hello world").unwrap();
        std::fs::create_dir(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub").join("nested.txt"), b"nested").unwrap();
        let purpose = format!("unit-test-{}", rand::random::<u64>());
        let (body, length) = zip_body(
            vec![
                (dir.join("hello.txt"), "hello.txt".into()),
                (dir.join("sub"), "sub".into()),
            ],
            &purpose,
        )
        .await
        .unwrap();
        let bytes = axum::body::to_bytes(body, length as usize).await.unwrap();
        assert_eq!(bytes.len() as u64, length);
        assert_eq!(&bytes[..4], &[0x50, 0x4b, 0x03, 0x04]);
        assert!(bytes.windows(4).any(|window| window == [0x50, 0x4b, 0x01, 0x02]));
        assert!(bytes.windows(9).any(|window| window == b"hello.txt"));
        assert!(bytes.windows(14).any(|window| window == b"sub/nested.txt"));
        assert!(bytes.windows(11).any(|window| window == b"hello world"));
        assert!(bytes.windows(6).any(|window| window == b"nested"));
        let prefix = format!(".rustcloud-{purpose}-");
        let leftover = std::fs::read_dir(std::env::temp_dir())
            .unwrap()
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().starts_with(&prefix));
        assert!(!leftover, "temporary ZIP was not removed");
        let _ = std::fs::remove_dir_all(dir);
    }
}
