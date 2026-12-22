/// BUFFERSTREAM Load payload for a live, video-only, low-delay stream.
///
/// The template is PlxNative's device-verified video-only payload (`PAYLOAD_V`, engine.rs) with
/// the envelope, app id and provider made variable. Key order is kept as a string template rather
/// than a serde map: the firmware's parser has not been read, so the bytes stay as close to the
/// proven ones as possible. The declared envelope matters: webOS 10 allocates decoder resources
/// against `adaptiveStreaming`, not the bitstream (PlxNative docs/webos10-resource-allocation.md).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadPayload {
    pub codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub provider: String,
    pub low_delay: bool,
    pub audio_sync: bool,
    /// `esInfo.pauseAtDecodeTime`; moonlight-tv sets it.
    pub pause_at_decode_time: bool,
    /// Adds `streamQualityInfoCorruptedFrame`, as moonlight-tv does.
    pub corrupted_frame_info: bool,
    /// `transmission.contentsType`. moonlight-tv measured WEBRTC as markedly lower video latency
    /// than LIVE on webOS 4 (ss4s smp_player.c).
    pub contents_type: &'static str,
    /// Declares the largest picture to come. A webOS 4 TV then changes between HDR and SDR
    /// "seamlessly": it freezes the picture for the change and, with WEBRTC contents, never lets
    /// it go, while it goes on reporting frames as shown.
    pub adaptive: bool,
    /// The largest picture declared with `adaptive`, when not the stream's own size and rate.
    pub envelope: Option<(u32, u32, u32)>,
    /// Ceiling of the pipeline's appsrc video queue in bytes; everything queued there is delay.
    pub video_buffer_max: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoCodec {
    H264,
    H265,
    Av1,
}

impl VideoCodec {
    const fn label(self) -> &'static str {
        match self {
            Self::H264 => "H264",
            Self::H265 => "H265",
            // As moonlight-tv's Starfish player names it (ss4s smp_video.c); not yet seen on a TV.
            Self::Av1 => "AV1",
        }
    }
}

impl LoadPayload {
    pub fn live(codec: VideoCodec, width: u32, height: u32, fps: u32) -> Self {
        Self {
            codec,
            width,
            height,
            fps,
            provider: "gfnwebos".into(),
            low_delay: true,
            audio_sync: true,
            pause_at_decode_time: false,
            corrupted_frame_info: false,
            contents_type: "WEBRTC",
            adaptive: false,
            envelope: None,
            video_buffer_max: 1024 * 1024,
        }
    }

    pub fn to_json(&self, app_id: &str, window_id: Option<&str>) -> String {
        let corrupted = if self.corrupted_frame_info { r#""streamQualityInfoCorruptedFrame":true,"# } else { "" };
        let window = window_id.map_or(String::new(), |id| format!(r#","windowId":"{}""#, escape(id)));
        let adaptive = if self.adaptive {
            let (width, height, fps) = self.envelope.unwrap_or((self.width, self.height, self.fps));
            format!(
                r#","adaptiveStreaming":{{"audioOnly":false,"maxWidth":{},"maxHeight":{},"maxFrameRate":{}}}"#,
                width, height, fps
            )
        } else {
            String::new()
        };
        format!(
            concat!(
                r#"{{"args":[{{"mediaTransportType":"BUFFERSTREAM","option":{{"appId":"{app}"{window},"#,
                r#""externalStreamingInfo":{{"contents":{{"codec":{{"video":"{codec}"}},"#,
                r#""esInfo":{{"pauseAtDecodeTime":{pause},"ptsToDecode":0,"seperatedPTS":true}},"#,
                r#""format":"RAW","provider":"{provider}"}},"#,
                r#""streamQualityInfo":true,"streamQualityInfoNonFlushable":true,{corrupted}"#,
                r#""audioSync":{audio_sync},"restartStreaming":false,"#,
                r#""bufferingCtrInfo":{{"bufferMaxLevel":0,"bufferMinLevel":0,"preBufferByte":0,"#,
                r#""qBufferLevelAudio":0,"qBufferLevelVideo":0,"#,
                r#""srcBufferLevelAudio":{{"minimum":1,"maximum":32768}},"#,
                r#""srcBufferLevelVideo":{{"minimum":1,"maximum":{video_buffer_max}}}}}}},"#,
                r#""needAudio":false,"queryPosition":false,"lowDelayMode":{low_delay},"#,
                r#""transmission":{{"contentsType":"{contents_type}"}}{adaptive}}}}}]}}"#,
            ),
            app = escape(app_id),
            window = window,
            codec = self.codec.label(),
            provider = escape(&self.provider),
            audio_sync = self.audio_sync,
            pause = self.pause_at_decode_time,
            corrupted = corrupted,
            low_delay = self.low_delay,
            video_buffer_max = self.video_buffer_max,
            contents_type = self.contents_type,
            adaptive = adaptive,
        )
    }
}

/// Pictures larger than Full HD, or faster than 60 fps, need `adaptiveStreaming` in the Load
/// payload: without it a webOS 4 TV gives the decoder resources for 1920x1088 at 60 fps only. On a
/// UM7400 the firmware refused a 4K picture as a fatal error ("This size is large than resource
/// max_width*max_height"), and turned 1080p at 120 fps into coloured noise without any error.
pub fn needs_envelope(width: u32, height: u32, fps: u32) -> bool {
    width > 1920 || height > 1088 || fps > 60
}

/// Whether the pipeline must be restarted for this HDR callback. With `adaptiveStreaming` a webOS
/// 4 TV freezes the picture for good at a change between HDR and SDR, but shows whichever the
/// stream starts with: the first callback only sets what the pipeline shows.
pub fn hdr_changed(shown: &mut Option<i64>, now: i64) -> bool {
    shown.replace(now).is_some_and(|before| before != now)
}

fn escape(value: &str) -> String {
    serde_json::to_string(value).map(|s| s[1..s.len() - 1].to_owned()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PlxNative's PAYLOAD_V with only the variable fields substituted.
    const PLX_PAYLOAD_V: &str = r#"{"args":[{"mediaTransportType":"BUFFERSTREAM","option":{"appId":"@APPID@","externalStreamingInfo":{"contents":{"codec":{"video":"H264"},"esInfo":{"pauseAtDecodeTime":false,"ptsToDecode":0,"seperatedPTS":true},"format":"RAW","provider":"plxnative"},"streamQualityInfo":true,"streamQualityInfoNonFlushable":true,"audioSync":true,"restartStreaming":false,"bufferingCtrInfo":{"bufferMaxLevel":0,"bufferMinLevel":0,"preBufferByte":0,"qBufferLevelAudio":0,"qBufferLevelVideo":0,"srcBufferLevelAudio":{"minimum":1,"maximum":32768},"srcBufferLevelVideo":{"minimum":1,"maximum":8388608}}},"needAudio":false,"queryPosition":false,"lowDelayMode":true,"transmission":{"contentsType":"LIVE"},"adaptiveStreaming":{"audioOnly":false,"maxWidth":1920,"maxHeight":1080,"maxFrameRate":30}}}]}"#;

    #[test]
    fn matches_the_device_verified_template() {
        let mut payload = LoadPayload::live(VideoCodec::H264, 1920, 1080, 30);
        payload.provider = "plxnative".into();
        payload.contents_type = "LIVE";
        payload.adaptive = true;
        payload.video_buffer_max = 8_388_608;
        assert_eq!(payload.to_json("@APPID@", None), PLX_PAYLOAD_V);
    }

    #[test]
    fn window_id_follows_app_id_and_output_is_valid_json() {
        let mut payload = LoadPayload::live(VideoCodec::H265, 3840, 2160, 60);
        let json = payload.to_json("com.x", Some("_Window_Id_1"));
        assert!(json.contains(r#""appId":"com.x","windowId":"_Window_Id_1","externalStreamingInfo""#));
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        let option = &parsed["args"][0]["option"];
        assert_eq!(option["externalStreamingInfo"]["contents"]["codec"]["video"], "H265");
        assert_eq!(option["transmission"]["contentsType"], "WEBRTC");
        assert!(option.get("adaptiveStreaming").is_none());
        payload.adaptive = true;
        let parsed: serde_json::Value = serde_json::from_str(&payload.to_json("com.x", None)).unwrap();
        assert_eq!(parsed["args"][0]["option"]["adaptiveStreaming"]["maxFrameRate"], 60);
    }

    #[test]
    fn only_pictures_larger_or_faster_than_full_hd_at_60_declare_an_envelope() {
        assert!(!needs_envelope(1920, 1080, 60));
        assert!(!needs_envelope(1280, 720, 30));
        assert!(needs_envelope(2560, 1440, 60));
        assert!(needs_envelope(3840, 2160, 60));
        assert!(needs_envelope(1920, 1080, 120));
    }

    #[test]
    fn the_first_hdr_callback_is_what_shows_and_only_later_changes_count() {
        let mut shown = None;
        assert!(!hdr_changed(&mut shown, 0)); // Hitman 2 starts in SDR
        assert!(!hdr_changed(&mut shown, 0));
        assert!(hdr_changed(&mut shown, 1)); // then turns to HDR
        assert!(hdr_changed(&mut shown, 0));
        let mut fresh = None;
        assert!(!hdr_changed(&mut fresh, 1)); // a new pipeline that starts in HDR
    }
}
