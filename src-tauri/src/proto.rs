//! โปรโตคอลรับส่งข้อมูลระหว่างเครื่อง
//!
//! - ใช้ TCP + Noise Protocol (Noise_XX_25519_ChaChaPoly_SHA256)
//!   ทั้งสองฝั่งพิสูจน์ตัวตนด้วย static key ที่ได้ตอนจับคู่ และทุกข้อความถูกเข้ารหัส
//! - เฟรมบนสายคือ [u16 ความยาว big-endian][ciphertext]
//! - ข้อความระดับแอปเป็น JSON (ดู `Msg`) ถูกแบ่งเป็นหลายเฟรมได้ถ้ายาว

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use snow::{Builder, HandshakeState, TransportState};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

pub const NOISE_PARAMS: &str = "Noise_XX_25519_ChaChaPoly_SHA256";
pub const PROLOGUE: &[u8] = b"cliplink/1";
const MAX_FRAME: usize = 65535;
const TAG_LEN: usize = 16;
const CHUNK: usize = MAX_FRAME - TAG_LEN;
/// ขนาดข้อความสูงสุดที่ยอมรับ (1 MB) กันการส่งข้อมูลยักษ์มาทำให้หน่วยความจำเต็ม
pub const MAX_MSG: usize = 1024 * 1024;
pub const IO_TIMEOUT: Duration = Duration::from_secs(10);
/// เวอร์ชันโปรโตคอล เพิ่มเมื่อเปลี่ยนรูปแบบข้อความจนเวอร์ชันเก่าคุยด้วยไม่ได้
/// (v0.1–v0.2 ไม่ได้ส่งค่านี้มา จะอ่านได้เป็น 0 ซึ่งยังคุยกันได้)
pub const PROTO_VERSION: u32 = 1;

pub type Res<T> = Result<T, String>;

fn e<E: std::fmt::Display>(err: E) -> String {
    err.to_string()
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Purpose {
    Pair,
    Clip,
    Ping,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum Msg {
    Hello {
        id: String,
        name: String,
        port: u16,
        purpose: Purpose,
        /// เวอร์ชันแอปของผู้ส่ง เช่น "0.3.0"
        #[serde(default)]
        app: String,
        #[serde(default)]
        proto: u32,
    },
    Decision {
        accept: bool,
    },
    Clip {
        text: String,
    },
    Ack {
        ok: bool,
        #[serde(default)]
        reason: Option<String>,
    },
}

/// รหัสประจำเครื่อง = 12 ตัวอักษรแรกของ SHA-256(public key)
/// ผูกกับกุญแจโดยตรง จึงปลอมรหัสเครื่องโดยไม่มีกุญแจไม่ได้
pub fn fingerprint(public_key: &[u8]) -> String {
    let h = Sha256::digest(public_key);
    hex::encode(&h[..6])
}

/// รหัสยืนยัน 6 หลักสำหรับจับคู่ คำนวณจาก handshake hash
/// ถ้ามีใครดักกลางทาง (MITM) รหัสสองฝั่งจะไม่ตรงกัน
pub fn sas_code(handshake_hash: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(b"cliplink-sas");
    h.update(handshake_hash);
    let d = h.finalize();
    let n = u32::from_be_bytes([d[0], d[1], d[2], d[3]]) % 1_000_000;
    let s = format!("{:06}", n);
    format!("{} {}", &s[..3], &s[3..])
}

pub fn generate_keypair() -> Res<(Vec<u8>, Vec<u8>)> {
    let kp = Builder::new(NOISE_PARAMS.parse().map_err(e)?)
        .generate_keypair()
        .map_err(e)?;
    Ok((kp.private, kp.public))
}

async fn write_frame(s: &mut TcpStream, data: &[u8]) -> Res<()> {
    if data.len() > MAX_FRAME {
        return Err("frame too large".into());
    }
    let mut buf = Vec::with_capacity(2 + data.len());
    buf.extend_from_slice(&(data.len() as u16).to_be_bytes());
    buf.extend_from_slice(data);
    timeout(IO_TIMEOUT, s.write_all(&buf))
        .await
        .map_err(|_| "หมดเวลาระหว่างส่งข้อมูล".to_string())?
        .map_err(e)
}

async fn read_frame(s: &mut TcpStream) -> Res<Vec<u8>> {
    read_frame_within(s, IO_TIMEOUT).await
}

async fn read_frame_within(s: &mut TcpStream, d: Duration) -> Res<Vec<u8>> {
    let fut = async {
        let mut len = [0u8; 2];
        s.read_exact(&mut len).await.map_err(e)?;
        let n = u16::from_be_bytes(len) as usize;
        let mut buf = vec![0u8; n];
        s.read_exact(&mut buf).await.map_err(e)?;
        Ok::<_, String>(buf)
    };
    timeout(d, fut)
        .await
        .map_err(|_| "หมดเวลาระหว่างรอข้อมูล".to_string())?
}

/// ช่องทางที่เข้ารหัสแล้ว หลัง handshake สำเร็จ
pub struct Channel {
    pub stream: TcpStream,
    pub transport: TransportState,
    pub remote_static: Vec<u8>,
    pub handshake_hash: Vec<u8>,
}

impl Channel {
    pub fn remote_id(&self) -> String {
        fingerprint(&self.remote_static)
    }

    pub async fn send(&mut self, msg: &Msg) -> Res<()> {
        let body = serde_json::to_vec(msg).map_err(e)?;
        if body.len() > MAX_MSG {
            return Err("ข้อความยาวเกิน 1 MB".into());
        }
        let mut plain = Vec::with_capacity(4 + body.len());
        plain.extend_from_slice(&(body.len() as u32).to_be_bytes());
        plain.extend_from_slice(&body);
        let mut out = vec![0u8; MAX_FRAME];
        for chunk in plain.chunks(CHUNK) {
            let n = self.transport.write_message(chunk, &mut out).map_err(e)?;
            write_frame(&mut self.stream, &out[..n]).await?;
        }
        Ok(())
    }

    pub async fn recv(&mut self) -> Res<Msg> {
        self.recv_within(IO_TIMEOUT).await
    }

    /// รอข้อความภายในเวลาที่กำหนด (ใช้ตอนรอผู้ใช้กดยืนยันจับคู่ ซึ่งนานกว่าปกติ)
    pub async fn recv_within(&mut self, d: Duration) -> Res<Msg> {
        let mut plain: Vec<u8> = Vec::new();
        let mut buf = vec![0u8; MAX_FRAME];
        let mut total: Option<usize> = None;
        loop {
            let wait = if total.is_none() && plain.is_empty() { d } else { IO_TIMEOUT };
            let frame = read_frame_within(&mut self.stream, wait).await?;
            let n = self
                .transport
                .read_message(&frame, &mut buf)
                .map_err(|_| "ถอดรหัสข้อมูลไม่สำเร็จ".to_string())?;
            plain.extend_from_slice(&buf[..n]);
            if total.is_none() && plain.len() >= 4 {
                let t = u32::from_be_bytes([plain[0], plain[1], plain[2], plain[3]]) as usize;
                if t > MAX_MSG {
                    return Err("ข้อความยาวเกินกำหนด".into());
                }
                total = Some(t);
            }
            if let Some(t) = total {
                if plain.len() >= 4 + t {
                    return serde_json::from_slice(&plain[4..4 + t]).map_err(e);
                }
            }
        }
    }
}

fn builder<'a>(private_key: &'a [u8]) -> Res<Builder<'a>> {
    Builder::new(NOISE_PARAMS.parse().map_err(e)?)
        .local_private_key(private_key)
        .map_err(e)?
        .prologue(PROLOGUE)
        .map_err(e)
}

async fn finish(stream: TcpStream, hs: HandshakeState) -> Res<Channel> {
    let remote_static = hs
        .get_remote_static()
        .ok_or("ไม่ได้รับกุญแจของอีกฝั่ง")?
        .to_vec();
    let handshake_hash = hs.get_handshake_hash().to_vec();
    let transport = hs.into_transport_mode().map_err(e)?;
    Ok(Channel {
        stream,
        transport,
        remote_static,
        handshake_hash,
    })
}

/// ฝั่งที่เป็นผู้เชื่อมต่อ (initiator) ของ Noise XX: -> e, <- e ee s es, -> s se
pub async fn handshake_initiator(mut stream: TcpStream, private_key: &[u8]) -> Res<Channel> {
    let _ = stream.set_nodelay(true);
    let mut hs = builder(private_key)?.build_initiator().map_err(e)?;
    let mut buf = vec![0u8; MAX_FRAME];
    let mut payload = vec![0u8; MAX_FRAME];
    let n = hs.write_message(&[], &mut buf).map_err(e)?;
    write_frame(&mut stream, &buf[..n]).await?;
    let m = read_frame(&mut stream).await?;
    hs.read_message(&m, &mut payload)
        .map_err(|_| "handshake ไม่สำเร็จ (อีกฝั่งไม่ใช่ ClipLink หรือเวอร์ชันไม่ตรงกัน)".to_string())?;
    let n = hs.write_message(&[], &mut buf).map_err(e)?;
    write_frame(&mut stream, &buf[..n]).await?;
    finish(stream, hs).await
}

pub async fn handshake_responder(mut stream: TcpStream, private_key: &[u8]) -> Res<Channel> {
    let _ = stream.set_nodelay(true);
    let mut hs = builder(private_key)?.build_responder().map_err(e)?;
    let mut buf = vec![0u8; MAX_FRAME];
    let mut payload = vec![0u8; MAX_FRAME];
    let m = read_frame(&mut stream).await?;
    hs.read_message(&m, &mut payload).map_err(e)?;
    let n = hs.write_message(&[], &mut buf).map_err(e)?;
    write_frame(&mut stream, &buf[..n]).await?;
    let m = read_frame(&mut stream).await?;
    hs.read_message(&m, &mut payload).map_err(e)?;
    finish(stream, hs).await
}

pub async fn connect(host: &str, port: u16, private_key: &[u8]) -> Res<Channel> {
    let addr = format!("{}:{}", host, port);
    let stream = timeout(Duration::from_secs(3), TcpStream::connect(&addr))
        .await
        .map_err(|_| format!("เชื่อมต่อ {} ไม่ทันเวลา", addr))?
        .map_err(|err| format!("เชื่อมต่อ {} ไม่ได้: {}", addr, err))?;
    timeout(IO_TIMEOUT, handshake_initiator(stream, private_key))
        .await
        .map_err(|_| "handshake หมดเวลา".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn handshake_and_messages_roundtrip() {
        let (a_priv, a_pub) = generate_keypair().unwrap();
        let (b_priv, b_pub) = generate_keypair().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let server = tokio::spawn(async move {
            let (s, _) = listener.accept().await.unwrap();
            let mut ch = handshake_responder(s, &b_priv).await.unwrap();
            let hello = ch.recv().await.unwrap();
            let clip = ch.recv().await.unwrap();
            ch.send(&Msg::Ack { ok: true, reason: None }).await.unwrap();
            (ch.remote_static.clone(), sas_code(&ch.handshake_hash), hello, clip)
        });

        let mut ch = connect("127.0.0.1", port, &a_priv).await.unwrap();
        assert_eq!(ch.remote_static, b_pub);
        let my_code = sas_code(&ch.handshake_hash);
        ch.send(&Msg::Hello {
            id: fingerprint(&a_pub),
            name: "A".into(),
            port: 1,
            purpose: Purpose::Clip,
            app: "test".into(),
            proto: PROTO_VERSION,
        })
        .await
        .unwrap();
        // ข้อความยาว (หลายเฟรม) + ภาษาไทย
        let long: String = "รหัสผ่าน🔑".repeat(20_000);
        ch.send(&Msg::Clip { text: long.clone() }).await.unwrap();
        let ack = ch.recv().await.unwrap();
        assert!(matches!(ack, Msg::Ack { ok: true, .. }));

        let (seen_pub, their_code, hello, clip) = server.await.unwrap();
        assert_eq!(seen_pub, a_pub);
        assert_eq!(my_code, their_code, "SAS ต้องตรงกันทั้งสองฝั่ง");
        assert!(matches!(hello, Msg::Hello { purpose: Purpose::Clip, .. }));
        match clip {
            Msg::Clip { text } => assert_eq!(text, long),
            _ => panic!("expected clip"),
        }
    }

    #[test]
    fn hello_from_old_version_still_parses() {
        // รูปแบบ hello ของ v0.2 ที่ไม่มี app/proto
        let old = r#"{"t":"hello","id":"abc","name":"Mac","port":47800,"purpose":"ping"}"#;
        match serde_json::from_str::<Msg>(old).unwrap() {
            Msg::Hello { app, proto, .. } => {
                assert_eq!(app, "");
                assert_eq!(proto, 0);
            }
            _ => panic!(),
        }
    }

    #[tokio::test]
    async fn sas_differs_between_sessions() {
        let (a_priv, _) = generate_keypair().unwrap();
        let (b_priv, _) = generate_keypair().unwrap();
        let mut codes = vec![];
        for _ in 0..2 {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let bp = b_priv.clone();
            let srv = tokio::spawn(async move {
                let (s, _) = listener.accept().await.unwrap();
                handshake_responder(s, &bp).await.unwrap()
            });
            let ch = connect("127.0.0.1", port, &a_priv).await.unwrap();
            srv.await.unwrap();
            codes.push(sas_code(&ch.handshake_hash));
        }
        assert_ne!(codes[0], codes[1]);
    }
}
