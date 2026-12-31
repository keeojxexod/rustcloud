//! Built-in Selective Forwarding Unit (SFU) powered by `str0m` over a shared UDP socket.
//! Prioritizes MCU/SFU mode for multi-participant and 1-on-1 calls; P2P remains as fallback.
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Once, OnceLock};
use std::time::{Duration, Instant};

use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::media::{Direction, KeyframeRequestKind, MediaData, MediaKind, Mid};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, Input, Output, Rtc};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot};

static CRYPTO_INIT: Once = Once::new();
static SFU_TX: OnceLock<Option<mpsc::UnboundedSender<SfuCmd>>> = OnceLock::new();

#[derive(Debug)]
enum SfuCmd {
    HandlePublisherOffer {
        pub_sid: String,
        uid: String,
        room_token: String,
        room_type: String,
        sdp: String,
        reply: oneshot::Sender<Result<String, String>>,
    },
    RequestSubscriberOffer {
        sub_sid: String,
        pub_sid: String,
        room_type: String,
        reply: oneshot::Sender<Result<String, String>>,
    },
    HandleSubscriberAnswer {
        sub_sid: String,
        pub_sid: String,
        room_type: String,
        sdp: String,
    },
    AddCandidate {
        sender_sid: String,
        target_sid: String,
        room_type: String,
        candidate: String,
    },
    RemoveSession {
        sid: String,
    },
}

struct PublisherPeer {
    #[allow(dead_code)]
    pub_sid: String,
    #[allow(dead_code)]
    uid: String,
    #[allow(dead_code)]
    room_token: String,
    #[allow(dead_code)]
    room_type: String,
    rtc: Rtc,
    tracks: Vec<(Mid, MediaKind)>,
    last_kf: Option<Instant>,
    last_discontinuity_kf: Option<Instant>,
    seen_rids: Vec<String>,
    last_video_rid: Option<str0m::media::Rid>,
    logged_video: bool,
}

struct SubscriberPeer {
    sub_sid: String,
    #[allow(dead_code)]
    pub_sid: String,
    #[allow(dead_code)]
    room_type: String,
    rtc: Rtc,
    pending: Option<SdpPendingOffer>,
    out_audio_mid: Option<Mid>,
    out_video_mid: Option<Mid>,
}

fn request_keyframe_with_fallback(
    w: &mut str0m::media::Writer<'_>,
    rid: Option<str0m::media::Rid>,
    preferred: KeyframeRequestKind,
) -> bool {
    let fallback = match preferred {
        KeyframeRequestKind::Pli => KeyframeRequestKind::Fir,
        KeyframeRequestKind::Fir => KeyframeRequestKind::Pli,
    };
    let kind = if w.is_request_keyframe_possible(preferred) {
        preferred
    } else if w.is_request_keyframe_possible(fallback) {
        fallback
    } else {
        return false;
    };
    w.request_keyframe(rid, kind).is_ok()
}

fn sdp_apply_max_bitrate(sdp: &str, max_kbps: u32) -> String {
    if max_kbps == 0 {
        return sdp.to_string();
    }
    let mut out = String::with_capacity(sdp.len() + 32);
    let mut in_video = false;
    let mut inserted = false;
    for line in sdp.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
        if trimmed.starts_with("m=video ") {
            in_video = true;
            inserted = false;
        } else if trimmed.starts_with("m=") {
            in_video = false;
        }
        out.push_str(line);
        if in_video && !inserted && trimmed.starts_with("c=") {
            out.push_str(&format!("b=AS:{}\r\n", max_kbps));
            inserted = true;
        }
    }
    out
}

fn discover_local_ips() -> Vec<IpAddr> {
    let mut ips = Vec::new();
    if let Ok(pub_ip) = std::env::var("RUSTCLOUD_SFU_PUBLIC_IP") {
        for part in pub_ip.split(',') {
            if let Ok(ip) = part.trim().parse::<IpAddr>() {
                if !ips.contains(&ip) {
                    ips.push(ip);
                }
            }
        }
    }
    if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("8.8.8.8:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                if !addr.ip().is_loopback() && !ips.contains(&addr.ip()) {
                    ips.push(addr.ip());
                }
            }
        }
    }
    let lo = IpAddr::V4(Ipv4Addr::LOCALHOST);
    if !ips.contains(&lo) {
        ips.push(lo);
    }
    ips
}

pub fn init_sfu() -> bool {
    if std::env::var("RUSTCLOUD_DISABLE_SFU").as_deref() == Ok("1") {
        return false;
    }
    SFU_TX
        .get_or_init(|| {
            CRYPTO_INIT.call_once(|| {
                str0m::crypto::from_feature_flags().install_process_default();
            });
            let port: u16 = std::env::var("RUSTCLOUD_SFU_PORT")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(8081);
            let std_sock = std::net::UdpSocket::bind(("0.0.0.0", port))
                .or_else(|_| std::net::UdpSocket::bind(("0.0.0.0", 0)))
                .ok()?;
            std_sock.set_nonblocking(true).ok()?;
            let bound_port = std_sock.local_addr().ok()?.port();
            let ips = discover_local_ips();
            let local_addrs: Vec<SocketAddr> = ips.into_iter().map(|ip| SocketAddr::new(ip, bound_port)).collect();
            let socket = UdpSocket::from_std(std_sock).ok()?;
            let (tx, rx) = mpsc::unbounded_channel();
            eprintln!("SFU: listening on UDP port {bound_port}, candidates: {local_addrs:?}");
            tokio::spawn(sfu_actor_loop(socket, local_addrs, rx));
            Some(tx)
        })
        .is_some()
}

pub fn sfu_enabled() -> bool {
    if std::env::var("RUSTCLOUD_DISABLE_SFU").as_deref() == Ok("1") {
        return false;
    }
    if tokio::runtime::Handle::try_current().is_err() {
        return false;
    }
    SFU_TX.get().map(|o| o.is_some()).unwrap_or_else(init_sfu)
}

fn sender() -> Option<&'static mpsc::UnboundedSender<SfuCmd>> {
    if !sfu_enabled() {
        return None;
    }
    SFU_TX.get().and_then(|o| o.as_ref())
}

pub async fn handle_publisher_offer(
    pub_sid: String,
    uid: String,
    room_token: String,
    room_type: String,
    sdp: String,
) -> Result<String, String> {
    let Some(tx) = sender() else {
        return Err("SFU disabled".to_string());
    };
    let (reply_tx, reply_rx) = oneshot::channel();
    tx.send(SfuCmd::HandlePublisherOffer {
        pub_sid,
        uid,
        room_token,
        room_type,
        sdp,
        reply: reply_tx,
    })
    .map_err(|_| "SFU actor closed".to_string())?;
    reply_rx.await.map_err(|_| "SFU reply dropped".to_string())?
}

pub async fn request_subscriber_offer(
    sub_sid: String,
    pub_sid: String,
    room_type: String,
) -> Result<String, String> {
    let Some(tx) = sender() else {
        return Err("SFU disabled".to_string());
    };
    let (reply_tx, reply_rx) = oneshot::channel();
    tx.send(SfuCmd::RequestSubscriberOffer {
        sub_sid,
        pub_sid,
        room_type,
        reply: reply_tx,
    })
    .map_err(|_| "SFU actor closed".to_string())?;
    reply_rx.await.map_err(|_| "SFU reply dropped".to_string())?
}

pub fn handle_subscriber_answer(sub_sid: String, pub_sid: String, room_type: String, sdp: String) {
    if let Some(tx) = sender() {
        let _ = tx.send(SfuCmd::HandleSubscriberAnswer {
            sub_sid,
            pub_sid,
            room_type,
            sdp,
        });
    }
}

pub fn add_candidate(sender_sid: String, target_sid: String, room_type: String, candidate: String) {
    if let Some(tx) = sender() {
        let _ = tx.send(SfuCmd::AddCandidate {
            sender_sid,
            target_sid,
            room_type,
            candidate,
        });
    }
}

pub fn remove_session(sid: String) {
    if let Some(tx) = sender() {
        let _ = tx.send(SfuCmd::RemoveSession { sid });
    }
}

fn add_local_candidates(rtc: &mut Rtc, local_addrs: &[SocketAddr]) {
    for addr in local_addrs {
        if let Ok(cand) = Candidate::host(*addr, "udp") {
            let _ = rtc.add_local_candidate(cand);
        }
    }
}

async fn sfu_actor_loop(
    socket: UdpSocket,
    local_addrs: Vec<SocketAddr>,
    mut rx: mpsc::UnboundedReceiver<SfuCmd>,
) {
    let local_bound = socket
        .local_addr()
        .unwrap_or_else(|_| SocketAddr::from(([0, 0, 0, 0], 8081)));
    let recv_dest = if local_bound.ip().is_unspecified() {
        local_addrs.first().copied().unwrap_or(local_bound)
    } else {
        local_bound
    };
    let mut publishers: HashMap<(String, String), PublisherPeer> = HashMap::new();
    let mut subscribers: HashMap<(String, String, String), SubscriberPeer> = HashMap::new();
    let mut buf = vec![0u8; 2048];
    let mut udp_log_count: u32 = 0;

    loop {
        publishers.retain(|_, p| p.rtc.is_alive());
        subscribers.retain(|_, s| s.rtc.is_alive());

        let mut room_pub_counts: HashMap<String, usize> = HashMap::new();
        for p in publishers.values() {
            *room_pub_counts.entry(p.room_token.clone()).or_insert(0) += 1;
        }

        let mut next_timeout = Instant::now() + Duration::from_millis(50);
        let mut media_to_forward: Vec<(String, String, MediaData)> = Vec::new();
        let mut kf_requests: Vec<(String, String, MediaKind, KeyframeRequestKind)> = Vec::new();

        for ((pub_sid, rtype), pub_peer) in publishers.iter_mut() {
            let room_pubs = room_pub_counts.get(&pub_peer.room_token).copied().unwrap_or(1);
            loop {
                match pub_peer.rtc.poll_output() {
                    Ok(Output::Transmit(t)) => {
                        let _ = socket.send_to(&t.contents, t.destination).await;
                    }
                    Ok(Output::Timeout(t)) => {
                        next_timeout = next_timeout.min(t);
                        break;
                    }
                    Ok(Output::Event(ev)) => match ev {
                        Event::IceConnectionStateChange(st) => {
                            eprintln!("SFU PUB ICE {} ({}): {:?}", pub_sid, rtype, st);
                        }
                        Event::MediaAdded(m) => {
                            eprintln!("SFU PUB MediaAdded {} ({}): mid={:?} kind={:?}", pub_sid, rtype, m.mid, m.kind);
                            if !pub_peer.tracks.iter().any(|(mid, _)| *mid == m.mid) {
                                pub_peer.tracks.push((m.mid, m.kind));
                            }
                        }
                        Event::MediaData(data) => {
                            if let Some(ref rid) = data.rid {
                                let r_str = rid.to_string();
                                if !pub_peer.seen_rids.contains(&r_str) {
                                    pub_peer.seen_rids.push(r_str.clone());
                                }
                                let want_rid = if room_pubs >= 4 {
                                    if pub_peer.seen_rids.iter().any(|r| r == "m") {
                                        "m"
                                    } else if pub_peer.seen_rids.iter().any(|r| r == "l") {
                                        "l"
                                    } else if pub_peer.seen_rids.iter().any(|r| r == "h") {
                                        "h"
                                    } else {
                                        pub_peer.seen_rids.first().map(|s| s.as_str()).unwrap_or("")
                                    }
                                } else if pub_peer.seen_rids.iter().any(|r| r == "h") {
                                    "h"
                                } else if pub_peer.seen_rids.iter().any(|r| r == "m") {
                                    "m"
                                } else {
                                    pub_peer.seen_rids.first().map(|s| s.as_str()).unwrap_or("")
                                };
                                if r_str.as_str() != want_rid {
                                    continue;
                                }
                                pub_peer.last_video_rid = Some(*rid);
                            }
                            if !data.params.spec().codec.is_audio() && !pub_peer.logged_video {
                                pub_peer.logged_video = true;
                                eprintln!(
                                    "SFU PUB first video MediaData {} ({}): codec={:?} pt={:?} rid={:?} len={}",
                                    pub_sid,
                                    rtype,
                                    data.params.spec().codec,
                                    data.params.pt(),
                                    data.rid,
                                    data.data.len()
                                );
                            }
                            if !data.contiguous {
                                let should_req = pub_peer
                                    .last_discontinuity_kf
                                    .map(|t| t.elapsed() >= Duration::from_millis(300))
                                    .unwrap_or(true);
                                if should_req {
                                    if let Some(mut w) = pub_peer.rtc.writer(data.mid) {
                                        if request_keyframe_with_fallback(
                                            &mut w,
                                            data.rid,
                                            KeyframeRequestKind::Pli,
                                        ) {
                                            pub_peer.last_discontinuity_kf = Some(Instant::now());
                                        }
                                    }
                                }
                            }
                            media_to_forward.push((pub_sid.clone(), rtype.clone(), data));
                        }
                        _ => {}
                    },
                    Err(_) => break,
                }
            }
        }

        for (pub_sid, rtype, data) in media_to_forward {
            for ((_, s_pub, s_rtype), sub) in subscribers.iter_mut() {
                if *s_pub != pub_sid || *s_rtype != rtype {
                    continue;
                }
                let out_mid = match data.params.spec().codec.is_audio() {
                    true => sub.out_audio_mid,
                    false => sub.out_video_mid,
                };
                let Some(mid) = out_mid else {
                    continue;
                };
                let Some(mut writer) = sub.rtc.writer(mid) else {
                    continue;
                };
                let Some(pt) = writer.match_params(data.params) else {
                    if !data.params.spec().codec.is_audio() {
                        eprintln!(
                            "SFU SUB match_params None for {} <- {}: codec={:?} fmtp={:?}",
                            sub.sub_sid,
                            s_pub,
                            data.params.spec().codec,
                            data.params.spec().format
                        );
                    }
                    continue;
                };
                if let Some(o) = data.ext_vals.video_orientation {
                    writer = writer.video_orientation(o);
                }
                if let Some(cs) = data.ext_vals.color_space {
                    writer = writer.color_space(cs);
                }
                let _ = writer.write(pt, data.network_time, data.time, data.data.clone());
            }
        }

        for ((_, s_pub, s_rtype), sub) in subscribers.iter_mut() {
            loop {
                match sub.rtc.poll_output() {
                    Ok(Output::Transmit(t)) => {
                        let _ = socket.send_to(&t.contents, t.destination).await;
                    }
                    Ok(Output::Timeout(t)) => {
                        next_timeout = next_timeout.min(t);
                        break;
                    }
                    Ok(Output::Event(Event::IceConnectionStateChange(st))) => {
                        eprintln!("SFU SUB ICE {} <- {}: {:?}", sub.sub_sid, s_pub, st);
                        if st == str0m::IceConnectionState::Connected {
                            kf_requests.push((
                                s_pub.clone(),
                                s_rtype.clone(),
                                MediaKind::Video,
                                KeyframeRequestKind::Pli,
                            ));
                        }
                    }
                    Ok(Output::Event(Event::KeyframeRequest(req))) => {
                        let kind = if sub.out_audio_mid == Some(req.mid) {
                            MediaKind::Audio
                        } else {
                            MediaKind::Video
                        };
                        kf_requests.push((s_pub.clone(), s_rtype.clone(), kind, req.kind));
                    }
                    Ok(Output::Event(_)) => {}
                    Err(_) => break,
                }
            }
        }

        for (pub_sid, rtype, kind, kf_kind) in kf_requests {
            if let Some(pub_peer) = publishers.get_mut(&(pub_sid, rtype)) {
                if let Some((mid, _)) = pub_peer.tracks.iter().find(|(_, k)| *k == kind).copied() {
                    let should_req = pub_peer
                        .last_kf
                        .map(|t| t.elapsed() >= Duration::from_millis(100))
                        .unwrap_or(true);
                    if should_req {
                        if let Some(mut w) = pub_peer.rtc.writer(mid) {
                            let req_rid = if kind == MediaKind::Video {
                                pub_peer.last_video_rid
                            } else {
                                None
                            };
                            if request_keyframe_with_fallback(&mut w, req_rid, kf_kind) {
                                pub_peer.last_kf = Some(Instant::now());
                            }
                        }
                    }
                }
            }
        }

        let wait_dur = next_timeout
            .saturating_duration_since(Instant::now())
            .max(Duration::from_millis(1));

        tokio::select! {
            _ = tokio::time::sleep(wait_dur) => {
                let now = Instant::now();
                for p in publishers.values_mut() {
                    let _ = p.rtc.handle_input(Input::Timeout(now));
                }
                for s in subscribers.values_mut() {
                    let _ = s.rtc.handle_input(Input::Timeout(now));
                }
            }
            res = socket.recv_from(&mut buf) => {
                if let Ok((n, source)) = res {
                    if let Ok(contents) = buf[..n].try_into() {
                        let input = Input::Receive(
                            Instant::now(),
                            Receive {
                                proto: Protocol::Udp,
                                source,
                                destination: recv_dest,
                                contents,
                            },
                        );
                        let accepted = if let Some(p) = publishers.values_mut().find(|p| p.rtc.accepts(&input)) {
                            let _ = p.rtc.handle_input(input);
                            true
                        } else if let Some(s) = subscribers.values_mut().find(|s| s.rtc.accepts(&input)) {
                            let _ = s.rtc.handle_input(input);
                            true
                        } else {
                            false
                        };
                        if !accepted || udp_log_count < 10 {
                            udp_log_count += 1;
                            eprintln!("SFU UDP {}B from {} -> {} accepted={}", n, source, recv_dest, accepted);
                        }
                    }
                }
            }
            maybe_cmd = rx.recv() => {
                let Some(cmd) = maybe_cmd else {
                    break;
                };
                handle_cmd(cmd, &local_addrs, &mut publishers, &mut subscribers);
            }
        }
    }
}

fn handle_cmd(
    cmd: SfuCmd,
    local_addrs: &[SocketAddr],
    publishers: &mut HashMap<(String, String), PublisherPeer>,
    subscribers: &mut HashMap<(String, String, String), SubscriberPeer>,
) {
    match cmd {
        SfuCmd::HandlePublisherOffer {
            pub_sid,
            uid,
            room_token,
            room_type,
            sdp,
            reply,
        } => {
            let res = (|| -> Result<String, String> {
                let offer = SdpOffer::from_sdp_string(&sdp).map_err(|e| format!("bad offer: {e:?}"))?;
                let key = (pub_sid.clone(), room_type.clone());
                if let Some(existing) = publishers.get_mut(&key) {
                    let ans = existing
                        .rtc
                        .sdp_api()
                        .accept_offer(offer)
                        .map_err(|e| format!("re-offer failed: {e:?}"))?;
                    return Ok(ans.to_sdp_string());
                }
                let mut rtc = Rtc::builder().build(Instant::now());
                add_local_candidates(&mut rtc, local_addrs);
                let ans = rtc
                    .sdp_api()
                    .accept_offer(offer)
                    .map_err(|e| format!("accept_offer failed: {e:?}"))?;
                subscribers.retain(|(_, s_pub, s_rtype), _| !(s_pub == &pub_sid && s_rtype == &room_type));
                publishers.insert(
                    key,
                    PublisherPeer {
                        pub_sid,
                        uid,
                        room_token,
                        room_type,
                        rtc,
                        tracks: Vec::new(),
                        last_kf: None,
                        last_discontinuity_kf: None,
                        seen_rids: Vec::new(),
                        last_video_rid: None,
                        logged_video: false,
                    },
                );
                Ok(ans.to_sdp_string())
            })();
            let _ = reply.send(res);
        }
        SfuCmd::RequestSubscriberOffer {
            sub_sid,
            pub_sid,
            room_type,
            reply,
        } => {
            let key = (sub_sid.clone(), pub_sid.clone(), room_type.clone());
            if let Some(existing) = subscribers.get(&key) {
                if existing.rtc.is_alive() {
                    let _ = reply.send(Err("already subscribed".to_string()));
                    return;
                }
            }
            let res = (|| -> Result<String, String> {
                let mut rtc = Rtc::builder().build(Instant::now());
                add_local_candidates(&mut rtc, local_addrs);
                let mut change = rtc.sdp_api();
                let out_audio_mid = if room_type != "screen" {
                    Some(change.add_media(
                        MediaKind::Audio,
                        Direction::SendOnly,
                        Some(pub_sid.clone()),
                        None,
                        None,
                    ))
                } else {
                    None
                };
                let out_video_mid = Some(change.add_media(
                    MediaKind::Video,
                    Direction::SendOnly,
                    Some(pub_sid.clone()),
                    None,
                    None,
                ));
                let (offer, pending) = change
                    .apply()
                    .ok_or_else(|| "failed to create subscriber offer".to_string())?;
                let max_kbps: u32 = std::env::var("RUSTCLOUD_SFU_MAX_BITRATE_KBPS")
                    .ok()
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                let sdp = sdp_apply_max_bitrate(&offer.to_sdp_string(), max_kbps);
                subscribers.insert(
                    key,
                    SubscriberPeer {
                        sub_sid,
                        pub_sid,
                        room_type,
                        rtc,
                        pending: Some(pending),
                        out_audio_mid,
                        out_video_mid,
                    },
                );
                Ok(sdp)
            })();
            let _ = reply.send(res);
        }
        SfuCmd::HandleSubscriberAnswer {
            sub_sid,
            pub_sid,
            room_type,
            sdp,
        } => {
            if let Some(sub) = subscribers.get_mut(&(sub_sid.clone(), pub_sid.clone(), room_type)) {
                if let Some(pending) = sub.pending.take() {
                    match SdpAnswer::from_sdp_string(&sdp) {
                        Ok(answer) => {
                            if let Err(e) = sub.rtc.sdp_api().accept_answer(pending, answer) {
                                eprintln!("SFU SUB accept_answer err for {sub_sid} <- {pub_sid}: {e:?}");
                            }
                        }
                        Err(e) => {
                            eprintln!("SFU SUB bad answer sdp for {sub_sid} <- {pub_sid}: {e:?}");
                        }
                    }
                }
            }
        }
        SfuCmd::AddCandidate {
            sender_sid,
            target_sid,
            room_type,
            candidate,
        } => {
            let cand_str = candidate.strip_prefix("a=").unwrap_or(&candidate);
            let cand = match Candidate::from_sdp_string(cand_str) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("SFU CAND PARSE ERR: {cand_str} -> {e:?}");
                    return;
                }
            };
            if sender_sid == target_sid {
                if let Some(p) = publishers.get_mut(&(sender_sid, room_type)) {
                    p.rtc.add_remote_candidate(cand);
                }
            } else if let Some(s) = subscribers.get_mut(&(sender_sid, target_sid, room_type)) {
                s.rtc.add_remote_candidate(cand);
            }
        }
        SfuCmd::RemoveSession { sid } => {
            publishers.retain(|(p_sid, _), _| p_sid != &sid);
            subscribers.retain(|(s_sid, p_sid, _), _| s_sid != &sid && p_sid != &sid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sfu_3_participant_offer_subscribe_and_answer_flow() {
        assert!(sfu_enabled(), "SFU should be enabled in tokio runtime");

        // Client A builds a publisher offer (audio + video SendRecv)
        let mut client_a = Rtc::builder().build(Instant::now());
        let mut ch_a = client_a.sdp_api();
        ch_a.add_media(MediaKind::Audio, Direction::SendRecv, None, None, None);
        ch_a.add_media(MediaKind::Video, Direction::SendRecv, None, None, None);
        let (offer_a, pending_a) = ch_a.apply().unwrap();

        let ans_a_sdp = handle_publisher_offer(
            "sid-a".into(),
            "alice".into(),
            "room1".into(),
            "video".into(),
            offer_a.to_sdp_string(),
        )
        .await
        .expect("publisher offer accepted");
        assert!(ans_a_sdp.contains("a=candidate:"), "missing ICE candidate in SFU answer");
        let ans_a = SdpAnswer::from_sdp_string(&ans_a_sdp).unwrap();
        client_a.sdp_api().accept_answer(pending_a, ans_a).unwrap();

        // Clients B and C subscribe to A's stream via SFU
        for sub_sid in ["sid-b", "sid-c"] {
            let sub_offer_sdp = request_subscriber_offer(sub_sid.into(), "sid-a".into(), "video".into())
                .await
                .expect("subscriber offer generated");
            assert!(sub_offer_sdp.contains("m=audio"));
            assert!(sub_offer_sdp.contains("m=video"));
            assert!(sub_offer_sdp.contains("a=candidate:"));

            let mut client_sub = Rtc::builder().build(Instant::now());
            let sub_offer = SdpOffer::from_sdp_string(&sub_offer_sdp).unwrap();
            let sub_ans = client_sub.sdp_api().accept_offer(sub_offer).unwrap();
            handle_subscriber_answer(
                sub_sid.into(),
                "sid-a".into(),
                "video".into(),
                sub_ans.to_sdp_string(),
            );
        }

        // Duplicate requestoffer must NOT overwrite existing active subscriber
        let dup = request_subscriber_offer("sid-b".into(), "sid-a".into(), "video".into()).await;
        assert!(dup.is_err(), "duplicate requestoffer should not overwrite active subscriber");

        let cand = Candidate::from_sdp_string(
            "candidate:2020466618 1 udp 2122194687 10.8.0.2 45414 typ host generation 0 ufrag TbQZ network-id 1 network-cost 10",
        );
        assert!(cand.is_ok(), "should parse Android ICE candidate: {:?}", cand);

        remove_session("sid-a".into());
        remove_session("sid-b".into());
        remove_session("sid-c".into());
    }

    #[tokio::test]
    #[ignore]
    async fn sfu_5_participant_benchmark() {
        let t0 = Instant::now();
        let mut sids = Vec::new();
        for i in 0..5 {
            let sid = format!("bench-sid-{i}");
            let mut client = Rtc::builder().build(Instant::now());
            let mut ch = client.sdp_api();
            ch.add_media(MediaKind::Audio, Direction::SendRecv, None, None, None);
            ch.add_media(MediaKind::Video, Direction::SendRecv, None, None, None);
            let (offer, pending) = ch.apply().unwrap();
            let ans_sdp = handle_publisher_offer(
                sid.clone(),
                format!("user{i}"),
                "bench-room".into(),
                "video".into(),
                offer.to_sdp_string(),
            )
            .await
            .expect("pub offer");
            let ans = SdpAnswer::from_sdp_string(&ans_sdp).unwrap();
            client.sdp_api().accept_answer(pending, ans).unwrap();
            sids.push(sid);
        }

        for i in 0..5 {
            for j in 0..5 {
                if i == j {
                    continue;
                }
                let offer_sdp = request_subscriber_offer(
                    sids[i].clone(),
                    sids[j].clone(),
                    "video".into(),
                )
                .await
                .expect("sub offer");
                let mut sub_client = Rtc::builder().build(Instant::now());
                let offer = SdpOffer::from_sdp_string(&offer_sdp).unwrap();
                let ans = sub_client.sdp_api().accept_offer(offer).unwrap();
                handle_subscriber_answer(
                    sids[i].clone(),
                    sids[j].clone(),
                    "video".into(),
                    ans.to_sdp_string(),
                );
            }
        }
        let elapsed = t0.elapsed();
        eprintln!("SFU 5-participant (5 pub + 20 sub = 25 Rtc) setup took: {:?}", elapsed);
        for sid in sids {
            remove_session(sid);
        }
    }
}
