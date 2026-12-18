// Titles, years and covers: https://studio.blender.org/films/
// Progressive MP4s: https://video.blender.org/c/blender_open_movies/videos
// 4K archives: https://download.blender.org/demo/movies/
// Use the publisher's resolution labels. A widescreen film may use a
// 3840x1608 frame, with the actual height in the filename.
use super::{Entry, Kind, Resolution::*};

pub(crate) fn open_films() -> Vec<super::Entry> {
    let films = [
        (
            "Wing It!",
            "2023",
            "wing-it",
            "5a/7f/5a7f8d34e775b6697359b0b346768b00_s.webp",
            &[(
                FullHd,
                "9178581e-4d24-4a67-adf2-a30eadfaf32f-1080.mp4",
                226_484_097,
            )][..],
        ),
        (
            "Charge",
            "2022",
            "charge",
            "b5/70/b570f74834b1285d3c7d3b0d2931312f_s.webp",
            &[
                (
                    FourK,
                    "020223f7-9721-4288-afab-71594f8d2411-1608.mp4",
                    191_560_304,
                ),
                (
                    FullHd,
                    "01d4421b-55f7-4349-bb6c-b8aa3053ffe4-1080.mp4",
                    100_635_721,
                ),
                (
                    Hd,
                    "70528f27-fd51-479f-8146-abb5a7a81fff-720.mp4",
                    54_603_117,
                ),
            ],
        ),
        (
            "Sprite Fright",
            "2021",
            "sprite-fright",
            "0e/ba/0ebafd023db8012c9cf45729aae3f0a3_s.webp",
            &[
                (
                    FullHd,
                    "a69d68a5-a0e0-4a80-9d66-49f093c97aaf-804.mp4",
                    110_581_245,
                ),
                (
                    Hd,
                    "a69d68a5-a0e0-4a80-9d66-49f093c97aaf-720.mp4",
                    102_392_846,
                ),
            ],
        ),
        (
            "Coffee Run",
            "2020",
            "coffee-run",
            "e1/61/e16126cd776e07cb2df9984884302271_s.webp",
            &[
                (
                    FullHd,
                    "ff8fe61b-026f-4f07-b66b-2a790d6f6ab1-804.mp4",
                    42_603_365,
                ),
                (
                    Hd,
                    "ff8fe61b-026f-4f07-b66b-2a790d6f6ab1-720.mp4",
                    38_989_727,
                ),
            ],
        ),
        (
            "Spring",
            "2019",
            "spring",
            "b8/49/b84972d44b98524e033df9f2cb031c9d_s.webp",
            &[
                (
                    FullHd,
                    "3d95fb3d-c866-42c8-9db1-fe82f48ccb95-804.mp4",
                    110_388_897,
                ),
                (
                    Hd,
                    "3d95fb3d-c866-42c8-9db1-fe82f48ccb95-720.mp4",
                    97_446_257,
                ),
            ],
        ),
        (
            "Caminandes: Llamigos",
            "2016",
            "caminandes-3",
            "fe/e4/fee4b4ac994a3876e7fd952988d9ccb9_s.webp",
            &[
                (
                    FullHd,
                    "23f3ef79-15dc-44c5-aa45-cf92e78a4509-1080.mp4",
                    50_940_366,
                ),
                (
                    Hd,
                    "23f3ef79-15dc-44c5-aa45-cf92e78a4509-720.mp4",
                    29_113_055,
                ),
            ],
        ),
        (
            "Glass Half",
            "2015",
            "glass-half",
            "1d/4e/1d4ee689dd4c0d08ea7357041f040d6b_s.webp",
            &[
                (
                    FullHd,
                    "64222c8a-c4c7-4b3b-9850-7fb2078edcf6-1080.mp4",
                    41_836_933,
                ),
                (
                    Hd,
                    "64222c8a-c4c7-4b3b-9850-7fb2078edcf6-720.mp4",
                    26_959_910,
                ),
            ],
        ),
        (
            "Cosmos Laundromat: First Cycle",
            "2015",
            "cosmos-laundromat",
            "94/55/94559f6e2562bfc8498072adcfa56dfa_s.webp",
            &[
                (
                    FullHd,
                    "f507dfdc-e73e-45a4-9778-d758cbe1ce96-804.mp4",
                    229_615_260,
                ),
                (
                    Hd,
                    "f507dfdc-e73e-45a4-9778-d758cbe1ce96-720.mp4",
                    201_297_066,
                ),
            ],
        ),
        (
            "Tears of Steel",
            "2012",
            "tears-of-steel",
            "a9/bc/a9bc1e6f8c771621f1dc7ed06cfbb11c_s.webp",
            &[
                (
                    FullHd,
                    "8533ea43-4271-4a57-9694-e9d0b35e1aa1-800.mp4",
                    247_686_928,
                ),
                (FourK, "ToS/tearsofsteel_4k.mov.zip", 6_737_593_114),
                (
                    Hd,
                    "8533ea43-4271-4a57-9694-e9d0b35e1aa1-720.mp4",
                    225_159_290,
                ),
            ],
        ),
        (
            "Sintel",
            "2010",
            "sintel",
            "7b/1a/7b1ac6abc0c220d909b02a9c60500cf9_s.webp",
            &[
                (
                    FullHd,
                    "0eb052d0-fd51-43e6-aa33-ecdbf77a5d40-818.mp4",
                    239_096_915,
                ),
                (
                    Hd,
                    "0eb052d0-fd51-43e6-aa33-ecdbf77a5d40-720.mp4",
                    199_888_486,
                ),
            ],
        ),
        (
            "Big Buck Bunny",
            "2008",
            "big-buck-bunny",
            "bd/04/bd0431f8cc0400345741fa9e05036d7e_s.webp",
            &[
                (
                    FullHd,
                    "6402b77c-b61f-4a06-96ca-c8420a2becf4-1080.mp4",
                    276_266_905,
                ),
                (
                    FourK,
                    "BBB/bbb_sunflower_2160p_60fps_normal.mp4.zip",
                    671_868_845,
                ),
                (
                    Hd,
                    "6402b77c-b61f-4a06-96ca-c8420a2becf4-720.mp4",
                    153_020_278,
                ),
            ],
        ),
        (
            "Elephants Dream",
            "2006",
            "elephants-dream",
            "18/4e/184ef8780b4449281ed1540a9821d94c_s.webp",
            &[(
                Hd,
                "cccc3e60-0291-4ecc-aa56-39b2e2c7d0d5-720.mp4",
                117_134_159,
            )],
        ),
    ];

    let mut entries = Vec::new();
    for (title, year, slug, cover, editions) in films {
        for &(resolution, path, size) in editions {
            let (format, base) = if path.ends_with(".zip") {
                ("ZIP", "https://download.blender.org/demo/movies/")
            } else {
                (
                    "MP4",
                    "https://video.blender.org/object-storage/web_videos/",
                )
            };
            entries.push(Entry {
                title: title.into(),
                summary: format!("Blender Studio · CC BY · {format} · {}", resolution.label()),
                date: year.into(),
                size: Some(size),
                seeders: None,
                leechers: None,
                hash: None,
                target: format!("{base}{path}"),
                kind: Kind::Direct,
                cover: Some(format!(
                    "https://studio.blender.org/files/public/thumbnail/{cover}"
                )),
                page: Some(format!("https://studio.blender.org/projects/{slug}/")),
            });
        }
    }
    entries
}
