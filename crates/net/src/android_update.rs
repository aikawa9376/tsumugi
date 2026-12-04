//! A published APK is one replaceable file. An open file binds the offer
//! and its bytes together even while the operator publishes a newer APK.

use std::io::{self, Read, Seek, Write};
use std::path::Path;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::{Channel, Error, Remote};

const HEADER: usize = 44;
pub const MAX_ANDROID_APK_SIZE: u64 = 512 * 1024 * 1024;
const MAX_VERSION: u32 = 2_100_000_000;
const IDLE: Duration = Duration::from_secs(30);
const CHUNK: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AndroidUpdate {
    pub version_code: u32,
    pub size: u64,
    pub sha256: [u8; 32],
}

impl AndroidUpdate {
    fn encode(self) -> [u8; HEADER] {
        let mut bytes = [0; HEADER];
        bytes[..4].copy_from_slice(&self.version_code.to_be_bytes());
        bytes[4..12].copy_from_slice(&self.size.to_be_bytes());
        bytes[12..].copy_from_slice(&self.sha256);
        bytes
    }

    fn decode(bytes: [u8; HEADER]) -> io::Result<Self> {
        let offer = Self {
            version_code: u32::from_be_bytes(bytes[..4].try_into().unwrap()),
            size: u64::from_be_bytes(bytes[4..12].try_into().unwrap()),
            sha256: bytes[12..].try_into().unwrap(),
        };
        offer.validate()?;
        Ok(offer)
    }

    fn validate(self) -> io::Result<()> {
        if !(2..=MAX_VERSION).contains(&self.version_code) {
            return Err(invalid("invalid Android update version code"));
        }
        if !(1..=MAX_ANDROID_APK_SIZE).contains(&self.size) {
            return Err(invalid("invalid Android update size"));
        }
        Ok(())
    }
}

fn invalid(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// Publishes the verified APK supplied by the operator. The private parent
/// directory must already exist.
pub fn publish_apk(
    path: &Path,
    version_code: u32,
    mut apk: impl Read,
) -> io::Result<AndroidUpdate> {
    let mut staged = tempfile::NamedTempFile::new_in(parent(path))?;
    staged.write_all(&[0; HEADER])?;
    let mut hash = Sha256::new();
    let mut bytes = vec![0; CHUNK];
    let mut size = 0;
    loop {
        let n = apk.read(&mut bytes)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > MAX_ANDROID_APK_SIZE {
            return Err(invalid("Android update is too large"));
        }
        hash.update(&bytes[..n]);
        staged.write_all(&bytes[..n])?;
    }
    let offer = AndroidUpdate {
        version_code,
        size,
        sha256: hash.finalize().into(),
    };
    offer.validate()?;
    staged.rewind()?;
    staged.write_all(&offer.encode())?;
    staged.as_file().sync_all()?;

    let lock = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    lock.lock().map_err(io::Error::other)?;
    match std::fs::File::open(path) {
        Ok(mut current) => {
            let mut header = [0; HEADER];
            current.read_exact(&mut header)?;
            let current = AndroidUpdate::decode(header)?;
            if current == offer {
                return Ok(offer);
            }
            if current.version_code >= offer.version_code {
                return Err(invalid("publish an APK with a higher Android version code"));
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    staged.persist(path)?;
    Ok(offer)
}

async fn open_apk(path: &Path) -> io::Result<Option<(AndroidUpdate, tokio::fs::File)>> {
    let mut file = match tokio::fs::File::open(path).await {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    let mut header = [0; HEADER];
    file.read_exact(&mut header).await?;
    let offer = AndroidUpdate::decode(header)?;
    if file.metadata().await?.len() != HEADER as u64 + offer.size {
        return Err(invalid("published APK has the wrong size"));
    }
    Ok(Some((offer, file)))
}

async fn idle<T>(io: impl Future<Output = io::Result<T>>) -> io::Result<T> {
    tokio::time::timeout(IDLE, io).await?
}

pub(crate) async fn serve(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    path: Option<&Path>,
    download: bool,
) -> io::Result<()> {
    let hash = if download {
        let mut requested = [0; 32];
        idle(stream.read_exact(&mut requested)).await?;
        Some(requested)
    } else {
        None
    };
    let published = match path {
        Some(path) => open_apk(path).await?,
        None => None,
    };
    if let Some((offer, file)) =
        published.filter(|(offer, _)| hash.is_none_or(|hash| hash == offer.sha256))
    {
        idle(stream.write_u8(1)).await?;
        idle(stream.write_all(&offer.encode())).await?;
        if download {
            let mut file = file.take(offer.size);
            let mut bytes = vec![0; CHUNK];
            loop {
                let n = file.read(&mut bytes).await?;
                if n == 0 {
                    break;
                }
                idle(stream.write_all(&bytes[..n])).await?;
            }
        }
    } else {
        idle(stream.write_u8(0)).await?;
    }
    idle(stream.shutdown()).await
}

async fn read_offer(
    stream: &mut (impl AsyncRead + Unpin),
    quiet_close: bool,
) -> io::Result<Option<AndroidUpdate>> {
    let status = match idle(stream.read_u8()).await {
        Err(error) if quiet_close && error.kind() == io::ErrorKind::UnexpectedEof => {
            return Ok(None);
        }
        result => result?,
    };
    match status {
        0 => Ok(None),
        1 => {
            let mut header = [0; HEADER];
            idle(stream.read_exact(&mut header)).await?;
            AndroidUpdate::decode(header).map(Some)
        }
        _ => Err(invalid("invalid Android update reply")),
    }
}

async fn receive_apk(
    mut stream: impl AsyncRead + Unpin,
    expected: AndroidUpdate,
    output: &Path,
) -> io::Result<()> {
    let staged = tempfile::NamedTempFile::new_in(parent(output))?;
    let mut file = tokio::fs::File::from_std(staged.reopen()?);
    let mut hash = Sha256::new();
    let mut bytes = vec![0; CHUNK];
    let mut left = expected.size;
    while left != 0 {
        let count = left.min(CHUNK as u64) as usize;
        let n = idle(stream.read(&mut bytes[..count])).await?;
        if n == 0 {
            return Err(invalid("Android update download ended early"));
        }
        hash.update(&bytes[..n]);
        file.write_all(&bytes[..n]).await?;
        left -= n as u64;
    }
    let actual: [u8; 32] = hash.finalize().into();
    if actual != expected.sha256 {
        return Err(invalid("Android update SHA-256 does not match the offer"));
    }
    if idle(stream.read(&mut bytes[..1])).await? != 0 {
        return Err(invalid("Android update is larger than offered"));
    }
    file.flush().await?;
    drop(file);
    staged.persist(output)?;
    Ok(())
}

impl Remote {
    pub async fn android_update(&self) -> Result<Option<AndroidUpdate>, Error> {
        let mut stream = self.open(Channel::AndroidUpdateInfo).await?;
        // Older gateways close channels they do not recognize.
        Ok(read_offer(&mut stream, true).await?)
    }

    pub async fn download_android_update(
        &self,
        offer: AndroidUpdate,
        output: &Path,
    ) -> Result<(), Error> {
        offer.validate()?;
        let mut stream = self.open(Channel::AndroidUpdateApk).await?;
        idle(stream.write_all(&offer.sha256)).await?;
        idle(stream.flush()).await?;
        if read_offer(&mut stream, false).await? != Some(offer) {
            return Err(Error::Gateway(
                "the Android update changed or is no longer available".into(),
            ));
        }
        Ok(receive_apk(stream, offer, output).await?)
    }
}

#[cfg(test)]
#[path = "android_update_tests.rs"]
mod tests;
