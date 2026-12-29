//! Videos. Windows' own player decodes them and draws each picture straight onto a surface of the graphics card,
//! which the window then shows like any other picture.

use crate::desk::{Message, Post};
use crate::pictures;
use kit::windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
use kit::windows::Graphics::DirectX::Direct3D11::IDirect3DSurface;
use kit::windows::Media::Core::MediaSource;
use kit::windows::Media::Editing::{MediaClip, MediaComposition, VideoFramePrecision};
use kit::windows::Media::Playback::{MediaPlaybackSession, MediaPlayer, MediaPlayerFailedEventArgs};
use kit::windows::Storage::FileProperties::VideoOrientation;
use kit::windows::Storage::StorageFile;
use kit::windows::Storage::Streams::DataReader;
use kit::windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11SurfaceFromDXGISurface;
use kit::windows::core::{HSTRING, Interface, Ref, Result};
use kit::{Canvas, Picture, Pixels};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// What the player has to say.
#[derive(Debug)]
pub enum News { Frame, Opened, Ended, Failed(String) }

pub struct Film {
    player: MediaPlayer,
    session: MediaPlaybackSession,
    surface: Option<IDirect3DSurface>,
    pub picture: Option<Picture>,
    pub playing: bool,
    ended: bool,
    /// Tells this video from the ones before it.
    pub number: u32,
    /// A picture was announced and not yet fetched.
    waiting: Arc<AtomicBool>,
}

/// The largest side that is asked for.
const MOST: f64 = 3840.0;

impl Film {
    pub fn open(path: &str, volume: f32, muted: bool, number: u32, post: Post) -> Result<Film> {
        let player = MediaPlayer::new()?;
        player.SetIsVideoFrameServerEnabled(true)?;
        player.SetAutoPlay(false)?;
        player.SetIsMuted(muted)?;
        player.SetVolume(volume as f64)?;
        // Otherwise the keyboard's media keys and Windows' volume panel would show the app as a music player.
        player.CommandManager()?.SetIsEnabled(false)?;
        let waiting = Arc::new(AtomicBool::new(false));
        let tell = |news: fn() -> News| { let post = post.clone(); TypedEventHandler::new(move |_, _| { post.send(Message::Film(number, news())); Ok(()) }) };
        player.MediaOpened(&tell(|| News::Opened))?;
        player.MediaEnded(&tell(|| News::Ended))?;
        let (frames, ahead) = (post.clone(), waiting.clone());
        player.VideoFrameAvailable(&TypedEventHandler::new(move |_, _| {
            if !ahead.swap(true, Ordering::AcqRel) { frames.send(Message::Film(number, News::Frame)); }
            Ok(())
        }))?;
        let failed = post.clone();
        player.MediaFailed(&TypedEventHandler::new(move |_, about: Ref<MediaPlayerFailedEventArgs>| {
            let why = about.as_ref().map(|about| format!("{:?} {:?} {}", about.Error().unwrap_or_default(), about.ExtendedErrorCode().unwrap_or_default(), about.ErrorMessage().unwrap_or_default()));
            failed.send(Message::Film(number, News::Failed(why.unwrap_or_default())));
            Ok(())
        }))?;
        player.SetSource(&MediaSource::CreateFromUri(&Uri::CreateUri(&HSTRING::from(address(path)))?)?)?;
        let session = player.PlaybackSession()?;
        Ok(Film { player, session, surface: None, picture: None, playing: false, ended: false, number, waiting })
    }

    /// Fetches the picture that was announced.
    pub fn fetch(&mut self, canvas: &Canvas) -> Result<()> {
        if !self.waiting.swap(false, Ordering::AcqRel) { return Ok(()); }
        if self.surface.is_none() {
            let (w, h) = (self.session.NaturalVideoWidth()? as f64, self.session.NaturalVideoHeight()? as f64);
            if w == 0.0 || h == 0.0 { return Ok(()); }
            let scale = (MOST / w).min(MOST / h).min(1.0);
            let even = |side: f64| ((side * scale) as u32 & !1).max(2);
            let (picture, surface) = canvas.screen(even(w), even(h))?;
            // SAFETY: a plain call on a live object.
            self.surface = Some(unsafe { CreateDirect3D11SurfaceFromDXGISurface(&surface)? }.cast()?);
            self.picture = Some(picture);
        }
        self.player.CopyFrameToVideoSurface(self.surface.as_ref().expect("the surface just made"))
    }

    pub fn length(&self) -> f64 { self.session.NaturalDuration().map_or(0.0, seconds) }

    pub fn position(&self) -> f64 { if self.ended { self.length() } else { self.session.Position().map_or(0.0, seconds) } }

    pub fn seek(&mut self, to: f64) {
        self.ended = false;
        let _ = self.session.SetPosition(TimeSpan { Duration: (to.max(0.0) * 1e7) as i64 });
    }

    pub fn play(&mut self) {
        if self.ended { self.seek(0.0); }
        self.playing = true;
        let _ = self.player.Play();
    }

    pub fn pause(&mut self) {
        self.playing = false;
        let _ = self.player.Pause();
    }

    pub fn has_ended(&mut self) { (self.playing, self.ended) = (false, true); }

    pub fn sound(&self, volume: f32, muted: bool) {
        let _ = self.player.SetVolume(volume as f64);
        let _ = self.player.SetIsMuted(muted);
    }

    #[cfg(test)]
    pub fn heard(&self) -> (f32, bool) { (self.player.Volume().unwrap() as f32, self.player.IsMuted().unwrap()) }
}

impl Drop for Film { fn drop(&mut self) { let _ = self.player.Close(); } }

fn seconds(time: TimeSpan) -> f64 { time.Duration as f64 / 1e7 }

/// A path as an address, with everything that would mean something else in one written differently.
fn address(path: &str) -> String {
    let mut address = String::from(if path.starts_with(r"\\") { "file:" } else { "file:///" });
    for byte in path.bytes() {
        match byte {
            b'\\' => address.push('/'),
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b':' | b'/' => address.push(byte as char),
            _ => address.push_str(&format!("%{byte:02X}")),
        }
    }
    address
}

/// The first picture of a video, in full quality. The one the camera stores is only 160 points wide.
/// None if Windows can't read this kind of video, which it reports in many ways.
pub fn still(path: &str) -> Option<Pixels> {
    let read = || -> Result<Pixels> {
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
        let shown = file.Properties()?.GetVideoPropertiesAsync()?.join()?;
        let turned = matches!(shown.Orientation()?, VideoOrientation::Rotate90 | VideoOrientation::Rotate270);
        let (w, h) = fit(shown.Width()?, shown.Height()?, turned);
        let film = MediaComposition::new()?;
        film.Clips()?.Append(&MediaClip::CreateFromFileAsync(&file)?.join()?)?;
        let still = film.GetThumbnailAsync(TimeSpan::default(), w, h, VideoFramePrecision::NearestKeyFrame)?.join()?;
        let size = still.Size()? as u32;
        let reader = DataReader::CreateDataReader(&still.GetInputStreamAt(0)?)?;
        reader.LoadAsync(size)?.join()?;
        let mut data = vec![0u8; size as usize];
        reader.ReadBytes(&mut data)?;
        pictures::decode(data)
    };
    read().ok()
}

/// The size to ask for. Videos are stored in blocks, so 1080 lines come as 1088 of which the last 8 are empty and look green.
/// Windows only leaves those out when it is told the exact size. It also draws no more than 1080 lines, and leaves the rest green.
fn fit(w: u32, h: u32, turned: bool) -> (i32, i32) {
    if w == 0 || h == 0 { return (1920, 1080); }
    let (w, h) = if turned { (h as f64, w as f64) } else { (w as f64, h as f64) };
    let scale = (1920.0 / w).min(1080.0 / h).min(1.0);
    ((w * scale).round() as i32, (h * scale).round() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_addresses() {
        assert_eq!([fit(3840, 2160, false), fit(1920, 1080, true), fit(640, 480, false), fit(0, 0, false), fit(6240, 4160, false)], [(1920, 1080), (608, 1080), (640, 480), (1920, 1080), (1620, 1080)]);
        assert_eq!(address(r"C:\Işık #1\50%.mov"), "file:///C:/I%C5%9F%C4%B1k%20%231/50%25.mov");
        assert_eq!(address(r"\\nas\film\a.mp4"), "file://nas/film/a.mp4");
    }
}
