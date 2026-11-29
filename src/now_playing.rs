//! macOS Now Playing: the title, channel and progress in Control Center and on
//! the lock screen, and the keyboard's play/pause/skip keys, through the
//! MediaPlayer framework. The commands go through the same `media_session`
//! layer as Linux's MPRIS, so every system control acts like the player's own.
use crate::media_session::{self, Clock, Command, Snapshot, State};
use block2::RcBlock;
use futures::{StreamExt, channel::mpsc};
use gpui_kit::App;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, Message};
use objc2_app_kit::NSImage;
use objc2_foundation::{NSData, NSDictionary, NSNumber, NSString};
use objc2_media_player::{
    MPChangePlaybackPositionCommandEvent, MPMediaItemArtwork, MPMediaItemPropertyArtwork, MPMediaItemPropertyArtist, MPMediaItemPropertyPlaybackDuration,
    MPMediaItemPropertyTitle, MPNowPlayingInfoCenter, MPNowPlayingInfoPropertyElapsedPlaybackTime,
    MPNowPlayingInfoPropertyIsLiveStream, MPNowPlayingInfoPropertyPlaybackRate, MPNowPlayingPlaybackState,
    MPRemoteCommand, MPRemoteCommandCenter, MPRemoteCommandEvent, MPRemoteCommandHandlerStatus,
};
use std::cell::RefCell;
use std::ptr::NonNull;
use std::rc::Rc;

pub(crate) fn init(cx: &mut App) {
    let (tx, mut rx) = mpsc::unbounded::<Command>();
    register(tx);

    #[derive(Default)]
    struct Shown {
        last: Option<Snapshot>,
        time: f64,
        clock: Clock,
        art: Option<(String, Retained<MPMediaItemArtwork>)>,
    }
    let shown = Rc::new(RefCell::new(Shown::default()));
    let (art_tx, mut art_rx) = mpsc::unbounded::<(String, Vec<u8>)>();

    let state = shown.clone();
    media_session::follow(cx, move |snap, time, _| {
        let mut st = state.borrow_mut();
        let rate = snap.as_ref().map_or(0.0, |s| s.rate);
        let changed = snap != st.last;
        // macOS extrapolates the position from the rate; only correct it after a seek or stall
        if !changed && !st.clock.drifted(rate, time) {
            return;
        }
        let new_id = snap.as_ref().map(|s| s.id.clone()).filter(|id| st.art.as_ref().map(|(a, _)| a) != Some(id));
        st.clock.set(time);
        st.time = time;
        publish(snap.as_ref(), time, st.art.as_ref().filter(|(id, _)| snap.as_ref().is_some_and(|s| &s.id == id)).map(|(_, a)| &**a));
        st.last = snap;
        drop(st);
        // the thumbnail comes from the network: fetch it off the main thread
        if let Some(id) = new_id {
            let tx = art_tx.clone();
            std::thread::spawn(move || {
                if let Ok(bytes) = crate::api::http::get_bytes(&media_session::thumbnail_url(&id), &[]) {
                    let _ = tx.unbounded_send((id, bytes));
                }
            });
        }
    });

    let state = shown.clone();
    cx.spawn(async move |cx| {
        loop {
            futures::select_biased! {
                command = rx.next() => {
                    let Some(command) = command else { break };
                    cx.update(|cx| media_session::apply(command, cx));
                }
                art = art_rx.next() => {
                    let Some((id, bytes)) = art else { break };
                    let mut st = state.borrow_mut();
                    // a later video may have taken over while this one downloaded
                    if st.last.as_ref().is_none_or(|s| s.id != id) {
                        continue;
                    }
                    let Some(artwork) = artwork(&bytes) else { continue };
                    let rate = st.last.as_ref().map_or(0.0, |s| s.rate);
                    let time = st.clock.position(rate);
                    st.clock.set(time);
                    publish(st.last.as_ref(), time, Some(&artwork));
                    st.art = Some((id, artwork));
                }
            }
        }
    })
    .detach();
}

/// The cover shown next to the title, from the downloaded JPEG.
fn artwork(bytes: &[u8]) -> Option<Retained<MPMediaItemArtwork>> {
    unsafe {
        let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(bytes))?;
        let size = image.size();
        // the system asks for the image at the size it needs; one image serves every size
        let block = RcBlock::new(move |_: objc2_foundation::NSSize| NonNull::from(&*image));
        Some(MPMediaItemArtwork::initWithBoundsSize_requestHandler(MPMediaItemArtwork::alloc(), size, &block))
    }
}

/// Hooks the system commands up. They start disabled so the media keys keep
/// going to other apps until a video is loaded; `publish` enables them.
fn register(tx: mpsc::UnboundedSender<Command>) {
    unsafe {
        let center = MPRemoteCommandCenter::sharedCommandCenter();
        let hook = |cmd: &MPRemoteCommand, command: Command| {
            cmd.setEnabled(false);
            let tx = tx.clone();
            let block = RcBlock::new(move |_: NonNull<MPRemoteCommandEvent>| {
                let _ = tx.unbounded_send(command);
                MPRemoteCommandHandlerStatus::Success
            });
            // the center keeps the handler for the life of the app
            std::mem::forget(cmd.addTargetWithHandler(&block));
        };
        hook(&center.playCommand(), Command::Play);
        hook(&center.pauseCommand(), Command::Pause);
        hook(&center.togglePlayPauseCommand(), Command::Toggle);
        hook(&center.nextTrackCommand(), Command::Next);
        hook(&center.previousTrackCommand(), Command::Previous);

        let seek = center.changePlaybackPositionCommand();
        seek.setEnabled(false);
        let tx = tx.clone();
        let block = RcBlock::new(move |event: NonNull<MPRemoteCommandEvent>| {
            // SAFETY: this handler is only called for the change-position command
            let event = event.cast::<MPChangePlaybackPositionCommandEvent>();
            let _ = tx.unbounded_send(Command::Seek(event.as_ref().positionTime()));
            MPRemoteCommandHandlerStatus::Success
        });
        std::mem::forget(seek.addTargetWithHandler(&block));
    }
}

fn publish(snap: Option<&Snapshot>, time: f64, art: Option<&MPMediaItemArtwork>) {
    unsafe {
        let info = MPNowPlayingInfoCenter::defaultCenter();
        let commands = MPRemoteCommandCenter::sharedCommandCenter();
        let Some(s) = snap else {
            info.setNowPlayingInfo(None);
            info.setPlaybackState(MPNowPlayingPlaybackState::Stopped);
            for c in [commands.playCommand(), commands.pauseCommand(), commands.togglePlayPauseCommand(), commands.nextTrackCommand(), commands.previousTrackCommand()] {
                c.setEnabled(false);
            }
            commands.changePlaybackPositionCommand().setEnabled(false);
            return;
        };

        let text = |v: &str| -> Retained<AnyObject> { Retained::cast_unchecked(NSString::from_str(v)) };
        let number = |n: Retained<NSNumber>| -> Retained<AnyObject> { Retained::cast_unchecked(n) };
        let mut keys: Vec<&NSString> = vec![MPMediaItemPropertyTitle, MPMediaItemPropertyArtist];
        let mut values = vec![text(&s.title), text(&s.channel)];
        if s.duration > 0.0 {
            keys.push(MPMediaItemPropertyPlaybackDuration);
            values.push(number(NSNumber::new_f64(s.duration)));
        }
        if let Some(art) = art {
            keys.push(MPMediaItemPropertyArtwork);
            values.push(Retained::cast_unchecked(art.retain()));
        }
        keys.push(MPNowPlayingInfoPropertyElapsedPlaybackTime);
        values.push(number(NSNumber::new_f64(time)));
        keys.push(MPNowPlayingInfoPropertyPlaybackRate);
        values.push(number(NSNumber::new_f64(s.rate)));
        keys.push(MPNowPlayingInfoPropertyIsLiveStream);
        values.push(number(NSNumber::new_bool(s.live)));
        info.setNowPlayingInfo(Some(&NSDictionary::from_retained_objects(&keys, &values)));
        info.setPlaybackState(match s.state {
            State::Playing => MPNowPlayingPlaybackState::Playing,
            State::Paused => MPNowPlayingPlaybackState::Paused,
            State::Stopped => MPNowPlayingPlaybackState::Stopped,
        });

        commands.playCommand().setEnabled(true);
        commands.pauseCommand().setEnabled(true);
        commands.togglePlayPauseCommand().setEnabled(true);
        commands.nextTrackCommand().setEnabled(s.can_next);
        commands.previousTrackCommand().setEnabled(s.can_previous);
        commands.changePlaybackPositionCommand().setEnabled(s.can_seek());
    }
}
