//! A short-lived loopback origin for one viewer. Remote files are resolved by their host.
use base64::Engine;
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use tsumugi_protocol::{Answer, Ask};
use tsumugi_window_shared::link::Link;

#[derive(Clone)]
pub(super) struct Site {
    pub entry: PathBuf,
    pub host: Option<Link>,
}

impl Site {
    pub fn new(state: &super::State, tab: &super::Tab) -> Option<Self> {
        let super::Tab::Viewer(env, entry) = tab else {
            return None;
        };
        let host = if state.hosts.is_local(env) {
            None
        } else {
            if !matches!(&state.hosts.get(env)?.link,
                tsumugi_core::host::Link::Ready { version } if *version >= tsumugi_protocol::VIEWER_FILES
            ) {
                return None;
            }
            Some(state.link_in(env)?.clone())
        };
        Some(Self {
            entry: entry.clone(),
            host,
        })
    }

    async fn chunk(&self, relative: &Path, offset: u64) -> Option<(u64, Vec<u8>)> {
        let Some(host) = &self.host else {
            let root = self.entry.parent()?.to_owned();
            let path = relative.to_owned();
            return tokio::task::spawn_blocking(move || {
                use std::io::{Read, Seek, SeekFrom};
                let mut file = tsumugi_sys::fs::open_under(&root, &path)?;
                let total = file.metadata().ok()?.len();
                file.seek(SeekFrom::Start(offset)).ok()?;
                let mut bytes = Vec::new();
                file.take(512 * 1024).read_to_end(&mut bytes).ok()?;
                Some((total, bytes))
            })
            .await
            .ok()?;
        };
        let Answer::ViewerChunk { total, data } = host
            .ask(Ask::ViewerChunk {
                entry: self.entry.clone(),
                relative: relative.into(),
                offset,
            })
            .await
        else {
            return None;
        };
        Some((
            total,
            base64::engine::general_purpose::STANDARD
                .decode(data)
                .ok()?,
        ))
    }

    pub async fn source(&self) -> Result<String, String> {
        let name = Path::new(self.entry.file_name().ok_or("Missing file name")?);
        let mut bytes = Vec::new();
        loop {
            let (total, part) = self
                .chunk(name, bytes.len() as u64)
                .await
                .ok_or("Cannot read HTML")?;
            bytes.extend_from_slice(&part);
            if bytes.len() as u64 >= total {
                return Ok(String::from_utf8_lossy(&bytes).into_owned());
            }
            if part.is_empty() {
                return Err("Incomplete HTML".into());
            }
        }
    }

    #[cfg(target_os = "linux")]
    pub fn start(
        self,
        runtime: &tokio::runtime::Handle,
    ) -> Option<(String, tokio::task::JoinHandle<()>)> {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).ok()?;
        listener.set_nonblocking(true).ok()?;
        let addr = listener.local_addr().ok()?.to_string();
        let _guard = runtime.enter();
        let listener = TcpListener::from_std(listener).ok()?;
        let mut random = [0u8; 24];
        std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom").ok()?, &mut random)
            .ok()?;
        let prefix = format!(
            "/{}/",
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random)
        );
        let name = super::formats::file_url(Path::new(self.entry.file_name()?));
        let url = format!("http://{addr}{prefix}{}", name.strip_prefix("file:///")?);
        let task=runtime.spawn(async move {
            let mut requests=tokio::task::JoinSet::new();
            loop {
                tokio::select!{
                    Ok((mut socket,_))=listener.accept(), if requests.len()<16=>{
                        let (site,addr,prefix)=(self.clone(),addr.clone(),prefix.clone());
                        requests.spawn(async move {
                            if tokio::time::timeout(std::time::Duration::from_secs(30),site.serve(&mut socket,&addr,&prefix)).await.ok().flatten().is_none(){
                                let _=socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await;
                            }
                        });
                    }
                    _=requests.join_next(),if !requests.is_empty()=>{}
                }
            }
        });
        Some((url, task))
    }

    #[cfg(target_os = "linux")]
    async fn serve(&self, socket: &mut TcpStream, addr: &str, prefix: &str) -> Option<()> {
        let mut buf = [0; 16384];
        let mut end = 0;
        while !buf[..end].ends_with(b"\r\n\r\n") {
            let n = socket.read(&mut buf[end..]).await.ok()?;
            if n == 0 {
                return None;
            }
            end += n;
        }
        let mut lines = std::str::from_utf8(&buf[..end]).ok()?.lines();
        let target = lines.next()?.strip_prefix("GET ")?.split_once(' ')?.0;
        let mut headers = lines.filter_map(|line| line.split_once(':'));
        if !headers.any(|(key, val)| key.eq_ignore_ascii_case("host") && val.trim() == addr) {
            return None;
        }
        let path = relative(target.strip_prefix(prefix)?)?;
        let (total, mut part) = self.chunk(&path, 0).await?;
        let mime = tsumugi_core::viewers::media_type(&path);
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {total}\r\nConnection: close\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: sandbox allow-scripts allow-same-origin; default-src 'self' data: blob:; script-src 'self' 'unsafe-inline' 'unsafe-eval'; style-src 'self' 'unsafe-inline'; object-src 'none'; frame-src 'none'; frame-ancestors 'none'; worker-src 'none'; form-action 'none'; base-uri 'none'\r\n\r\n"
        );
        socket.write_all(header.as_bytes()).await.ok()?;
        let mut offset = 0;
        loop {
            socket.write_all(&part).await.ok()?;
            offset += part.len() as u64;
            if offset >= total || part.is_empty() {
                return Some(());
            }
            part = self.chunk(&path, offset).await?.1;
        }
    }
}

#[cfg(any(test, target_os = "linux"))]
fn relative(target: &str) -> Option<PathBuf> {
    let mut bytes = target.split(['?', '#']).next()?.bytes();
    let mut path = Vec::new();
    while let Some(b) = bytes.next() {
        path.push(if b == b'%' {
            let digits = [bytes.next()?, bytes.next()?];
            u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?
        } else {
            b
        });
    }
    let path = String::from_utf8(path).ok()?;
    (!path.contains(['\0', '\\']) && path.split('/').all(|p| !matches!(p, "" | "." | "..")))
        .then(|| path.into())
}

#[cfg(test)]
#[test]
fn viewer_paths_are_checked_after_decoding() {
    assert_eq!(relative("img/a%20b.png?v=1"), Some("img/a b.png".into()));
    for invalid in [
        "%2fetc/passwd",
        "..%2fsecret",
        "img/%2E%2e/x",
        "%00",
        "a%5cb",
        "%",
    ] {
        assert_eq!(relative(invalid), None);
    }
}
