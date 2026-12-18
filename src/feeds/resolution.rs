//! Labels describe the edition advertised by the publisher. Only inspecting
//! the finished video could confirm its actual encoded dimensions.
use super::{Entry, Kind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Resolution {
    FourK,
    FullHd,
    Hd,
}

impl Resolution {
    pub const ALL: [Self; 3] = [Self::FourK, Self::FullHd, Self::Hd];

    pub fn label(self) -> &'static str {
        match self {
            Self::FourK => "4K",
            Self::FullHd => "1080p",
            Self::Hd => "720p",
        }
    }

    fn parse(title: &str) -> Option<Self> {
        let mut uhd = false;
        let mut height = None;
        let lower = title.to_ascii_lowercase();
        for token in lower.split(|c: char| !c.is_ascii_alphanumeric()) {
            let value = match token {
                "4k" | "uhd" | "ultrahd" => {
                    uhd = true;
                    continue;
                }
                "2160p" | "2160p60" | "2160p50" | "3840x2160" | "4096x2160" => {
                    return Some(Self::FourK);
                }
                "1080p" | "1080p60" | "1080p50" | "1920x1080" => Self::FullHd,
                "720p" | "720p60" | "720p50" | "1280x720" => Self::Hd,
                _ => continue,
            };
            height = Some(value.min(height.unwrap_or(value)));
        }
        // A 1080p encode made from a UHD disc is still 1080p.
        height.or(uhd.then_some(Self::FourK))
    }
}

impl Entry {
    pub fn resolution(&self) -> Option<Resolution> {
        Resolution::parse(if self.kind == Kind::Direct {
            &self.summary
        } else {
            &self.title
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Resolution::{self, *};

    #[test]
    fn recognizes_video_editions_without_guessing_from_the_source_medium() {
        for name in [
            "Film (2160p)",
            "[4k] HDR",
            "Film.UHD.Remux",
            "Film_3840x2160",
            "4K-HLG",
            "2160P60",
        ] {
            assert_eq!(Resolution::parse(name), Some(FourK), "{name}");
        }
        assert_eq!(Resolution::parse("Film.1080p.UHD.BluRay"), Some(FullHd));
        assert_eq!(Resolution::parse("4K remaster [720P]"), Some(Hd));
        for name in ["4Kids", "64kbps", "Film.x265.HDR", "2160pages", "720"] {
            assert_eq!(Resolution::parse(name), None, "{name}");
        }
    }
}
