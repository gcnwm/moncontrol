//! GI 0.1.4.11. Identical ordered command lists share the first model/version's constant.
//! BuildGetCommand + GetCmds, GetModeList, GetConvertType and ScreenSizeItemList.
use super::{Converter, ShortModel};
use ShortModel::*;

use Converter::*;
use super::MODES;

type Reads = &'static [(u8, &'static [u16])];
type Modes = &'static [&'static str];
type Sizes = &'static [(i32, &'static str)];

// Static catalogs select the largest list. Only MAG272URDFE16 loses an option (ECO at V21).
#[derive(Clone, Copy)]
enum Options<T> {
    Fixed(T),
    Stages(u8, T, u8, T, T),
    Since(u8, T, T),
    Until(u8, T, T),
}

impl<T: Copy> Options<T> {
    fn at(self, version: Option<u8>) -> T {
        match self {
            Options::Fixed(items) => items,
            Options::Stages(a, first, b, middle, last) => match version {
                Some(v) if v < a => first,
                Some(v) if v < b => middle,
                _ => last,
            },
            Options::Since(at, before, after) => if version.is_some_and(|v| v < at) { before } else { after },
            Options::Until(at, before, after) => if version.is_some_and(|v| v >= at) { after } else { before },
        }
    }
}

use Options::*;

struct Row {
    reads: Reads,
    modes: Options<Modes>,
    converter: Options<Converter>,
    sizes: Options<Sizes>,
}

const fn row(reads: Reads, modes: Options<Modes>, converter: Options<Converter>, sizes: Options<Sizes>) -> Row {
    Row { reads, modes, converter, sizes }
}

impl ShortModel {
    fn row(self) -> Row {
        match self {
            Mpg27c => row(LOAD_MPG27C, Fixed(MODES_BASIC), Fixed(Base), Fixed(LEGACY)),
            Mpg27cq => row(LOAD_MPG27CQ, Fixed(MODES_BASIC), Fixed(Base), Fixed(LEGACY)),
            Mag241c => row(LOAD_MAG241C, Fixed(MODES_BASIC), Fixed(Base), Fixed(LEGACY)),
            Mag271c => row(LOAD_MAG241C, Fixed(MODES_BASIC), Fixed(Base), Fixed(LEGACY)),
            Mag241cr => row(LOAD_MAG241C, Fixed(MODES_BASIC), Fixed(Base), Fixed(LEGACY)),
            Mag271cr => row(LOAD_MAG241C, Fixed(MODES_BASIC), Fixed(Base), Fixed(LEGACY)),
            Mag271cqr => row(LOAD_MAG271CQR, Fixed(MODES_BASIC), Fixed(Base), Fixed(LEGACY)),
            Mpg27cq2 => row(LOAD_MPG27CQ, Fixed(MODES_BASIC), Fixed(Base), Fixed(LEGACY)),
            Mag321cqr => row(LOAD_MAG271CQR, Fixed(MODES_BASIC), Fixed(Base), Fixed(LEGACY)),
            Mag321curv => row(LOAD_MAG321CURV, Fixed(MODES_BASIC), Fixed(Base), Fixed(LEGACY)),
            Mag271r => row(LOAD_MAG271R, Fixed(MODES_BASIC), Fixed(Base), Fixed(LEGACY)),
            Mag322cqrv => row(LOAD_MAG322CQRV, Fixed(MODES_BASIC), Fixed(Base), Fixed(SIZES_0123)),
            Mpg341cqr => row(LOAD_MPG341CQR, Fixed(MODES_HDR), Fixed(Base), Fixed(ULTRA)),
            Mag271v => row(LOAD_MAG271R, Fixed(MODES_BASIC), Fixed(Base), Fixed(LEGACY)),
            Mpg341cqrv => row(LOAD_MPG341CQRV, Fixed(MODES_HDR), Fixed(Base), Fixed(ULTRA)),
            Mag251rx => row(LOAD_MAG251RX, Fixed(MODES_HDR), Fixed(Base), Fixed(SIZES_012)),
            Mag271qr => row(LOAD_MAG271QR, Fixed(MODES_HDR), Fixed(Base), Fixed(SIZES_012)),
            Mag272crx => row(LOAD_MAG271QR, Fixed(MODES_HDR), Fixed(Base), Fixed(SIZES_012)),
            Mag272cqr => row(LOAD_MAG271QR, Fixed(MODES_HDR), Fixed(Base), Fixed(SIZES_012)),
            Mag272r => row(LOAD_MAG271QR, Fixed(MODES_HDR), Fixed(Base), Fixed(SIZES_012)),
            Mag272qr => row(LOAD_MAG271QR, Fixed(MODES_HDR), Fixed(Base), Fixed(SIZES_012)),
            Mag322cqr => row(LOAD_MAG271QR, Fixed(MODES_HDR), Fixed(Base), Fixed(SIZES_012)),
            Mag322cr => row(LOAD_MAG271QR, Fixed(MODES_HDR), Fixed(Base), Fixed(SIZES_012)),
            Mag272c => row(LOAD_MAG271QR, Fixed(MODES_HDR), Fixed(Base), Fixed(SIZES_012)),
            Mag272 => row(LOAD_MAG271QR, Fixed(MODES_HDR), Fixed(Base), Fixed(SIZES_012)),
            Mag270cr => row(LOAD_MAG270CR, Fixed(MODES_BASIC), Fixed(Base), Fixed(SIZES_012)),
            Mag271cqp => row(LOAD_MAG271CQR, Fixed(MODES_BASIC), Fixed(Base), Fixed(LEGACY)),
            Mag272qp => row(LOAD_MAG271QR, Fixed(MODES_HDR), Fixed(Base), Fixed(SIZES_012)),
            Mag272cr => row(LOAD_MAG271QR, Fixed(MODES_HDR), Fixed(Base), Fixed(SIZES_012)),
            Mag322c => row(LOAD_MAG271QR, Fixed(MODES_HDR), Fixed(Base), Fixed(SIZES_012)),
            Mag301cr => row(LOAD_MAG271QR, Fixed(MODES_HDR), Fixed(Base), Fixed(WIDE)),
            Mag273 => row(LOAD_MAG271QR, Fixed(MODES_HDR), Fixed(Base), Fixed(SIZES_012)),
            Mag273r => row(LOAD_MAG271QR, Fixed(MODES_HDR), Fixed(Base), Fixed(SIZES_012)),
            Mag240cr => row(LOAD_MAG270CR, Fixed(MODES_BASIC), Fixed(Base), Fixed(SIZES_012)),
            Mag274 => row(LOAD_MAG274, Fixed(MODES_BASIC), Fixed(Base), Fixed(SIZES_012)),
            Mag274r => row(LOAD_MAG274, Fixed(MODES_BASIC), Fixed(Base), Fixed(SIZES_012)),
            Mag271vcr => row(LOAD_MAG270CR, Fixed(MODES_BASIC), Fixed(Base), Fixed(SIZES_012)),
            Mpg343cqr => row(LOAD_MPG343CQR, Since(51, MODES_SRGB, MODES_ECO), Fixed(Adobe), Fixed(ULTRA)),
            Mag274qrf => row(LOAD_MAG274QRF, Since(48, MODES_BASIC, MODES_P3), Fixed(Adobe), Fixed(SIZES_012)),
            Mag274qrfQd => row(LOAD_MAG274QRF, Stages(48, MODES_BASIC, 56, MODES_RGB, MODES_PREMIUM_RGB), Since(56, Rgb, QdV2), Fixed(SIZES_012)),
            Ag321cr => row(LOAD_MAG270CR, Fixed(MODES_SRGB), Fixed(Base), Fixed(SIZES_012)),
            Ag321cqr => row(LOAD_AG321CQR, Fixed(MODES_SRGB), Fixed(Base), Fixed(ULTRA)),
            Mag324cp => row(LOAD_MAG324CP, Fixed(MODES_ECO), Fixed(Adobe), Fixed(SIZES_012)),
            Pag304cr2 => row(LOAD_PAG304CR2, Fixed(MODES_SRGB), Fixed(Base), Fixed(ULTRA)),
            Mag272cqp => row(LOAD_MAG271QR, Fixed(MODES_HDR), Fixed(Base), Fixed(SIZES_012)),
            Mag322cqp => row(LOAD_MAG274, Fixed(MODES_BASIC), Fixed(Base), Fixed(SIZES_012)),
            Mag301rf => row(LOAD_MAG274QRF, Fixed(MODES_SRGB), Fixed(Base), Fixed(WIDE)),
            Mag245r => row(LOAD_MAG245R, Fixed(MODES_SRGB), Fixed(Base), Fixed(SIZES_012)),
            Mag275r => row(LOAD_MAG245R, Fixed(MODES_SRGB), Fixed(Base), Fixed(SIZES_012)),
            Mag273r2 => row(LOAD_MAG274, Fixed(MODES_SRGB), Fixed(Base), Fixed(SIZES_012)),
            Mag301cr3 => row(LOAD_MAG301CR3, Fixed(MODES_BASIC), Fixed(Base), Fixed(WIDE)),
            Mag274r2 => row(LOAD_MAG274R2, Since(48, MODES_BASIC, MODES_ECO), Fixed(Rgb), Fixed(SIZES_012)),
            Mag2742 => row(LOAD_MAG274R2, Since(48, MODES_BASIC, MODES_ECO), Fixed(Rgb), Fixed(SIZES_012)),
            Mag2732 => row(LOAD_MAG274, Fixed(MODES_SRGB), Fixed(Base), Fixed(SIZES_012)),
            Mag321qr => row(LOAD_MAG324CP, Fixed(MODES_ECO), Fixed(Adobe), Fixed(SIZES_012)),
            Mag274qrx => row(LOAD_MAG274QRX, Fixed(MODES_WIDE_GAMUT), Fixed(Full), Since(61, SIZES_0123, SIZES_01235)),
            Mag245r2 => row(LOAD_MAG245R2, Fixed(MODES_ECO), Fixed(Adobe), Fixed(SIZES_012)),
            Mag275r2 => row(LOAD_MAG245R2, Fixed(MODES_ECO), Fixed(Adobe), Fixed(SIZES_012)),
            Mag274cp => row(LOAD_MAG324CP, Fixed(MODES_ECO), Fixed(Adobe), Fixed(SIZES_012)),
            Mag281urf => row(LOAD_MAG281URF, Fixed(MODES_P3_ECO), Fixed(Rgb), Fixed(SIZES_0123)),
            Mag281urv => row(LOAD_MAG324CP, Fixed(MODES_ECO), Fixed(Adobe), Fixed(SIZES_012)),
            Mpg273cqr => row(LOAD_MPG273CQR, Fixed(MODES_ECO), Fixed(Adobe), Fixed(SIZES_012)),
            Mpg323cqr => row(LOAD_MPG273CQR, Fixed(MODES_ECO), Fixed(Adobe), Fixed(SIZES_012)),
            Mpg273cqrQd => row(LOAD_MPG273CQR, Since(56, MODES_CALIBRATION, MODES_PREMIUM_CALIBRATION), Since(56, Calibration, V2), Fixed(SIZES_012)),
            Mpg273cqrxQd => row(LOAD_MPG273CQRXQD, Since(56, MODES_CALIBRATION, MODES_PREMIUM_CALIBRATION), Since(56, Calibration, V2), Since(66, SIZES_0123, SIZES_01235)),
            Mag273cqr => row(LOAD_MAG273CQR, Fixed(MODES_ECO), Fixed(Eco), Fixed(SIZES_0123)),
            Mpg341qr => row(LOAD_MPG341QR, Fixed(MODES_ECO), Fixed(Adobe), Fixed(SIZES_01234)),
            Mpg321qrfQd => row(LOAD_MPG321QRFQD, Since(56, MODES_WIDE_GAMUT, MODES_PREMIUM_CALIBRATION), Since(56, Full, V2), Since(66, SIZES_0123, SIZES_01235)),
            Mpg321urQd => row(LOAD_MPG321URQD, Since(56, MODES_WIDE_GAMUT, MODES_PREMIUM_CALIBRATION), Since(56, Full, V2), Since(66, SIZES_0123, SIZES_01235)),
            Mpg321urQdXboxEdition => row(LOAD_MPG321URQD, Since(56, MODES_WIDE_GAMUT, MODES_PREMIUM_CALIBRATION), Since(56, Full, V2), Since(66, SIZES_0123, SIZES_01235)),
            Mag401qr => row(LOAD_MAG401QR, Fixed(MODES_ECO), Fixed(Eco), Fixed(SIZES_01234)),
            Mag321qrQd => row(LOAD_MAG321QRQD, Since(56, MODES_CALIBRATION, MODES_PREMIUM_CALIBRATION), Since(56, Calibration, V2), Since(66, SIZES_012, SIZES_0125)),
            Mag275cqrxf => row(LOAD_MAG275CQRXF, Fixed(MODES_ECO), Fixed(Eco), Fixed(SIZES_01235)),
            Mag325cqrxf => row(LOAD_MAG275CQRXF, Fixed(MODES_ECO), Fixed(Eco), Fixed(SIZES_01235)),
            Meg342cQdOled => row(LOAD_MEG342CQDOLED, Fixed(MODES), Since(56, Full, V2), Since(59, SIZES_01234, SIZES_0123478)),
            Mag325cqrfQd => row(LOAD_MAG325CQRFQD, Fixed(MODES), Since(56, Calibration, V2), Since(66, SIZES_012, SIZES_0125)),
            Mag275cqrfQd => row(LOAD_MAG325CQRFQD, Fixed(MODES), Since(56, Calibration, V2), Since(66, SIZES_012, SIZES_0125)),
            Mag323upf => row(LOAD_MAG323UPF, Fixed(MODES_ECO), Fixed(Eco), Fixed(SIZES_01235)),
            Mag322upf => row(LOAD_MAG323UPF, Fixed(MODES_ECO), Fixed(Eco), Fixed(SIZES_01235)),
            Mag274upf => row(LOAD_MAG274UPF, Fixed(MODES_ECO), Fixed(Eco), Fixed(SIZES_01235)),
            Mag341cqpQdOled => row(LOAD_MAG341CQPQDOLED, Fixed(MODES), Since(56, Full, V2), Fixed(SIZES_01234)),
            Mag274qrfQdE2 => row(LOAD_MAG274QRFQDE2, Fixed(MODES), Since(56, Full, V2), Fixed(SIZES_0123)),
            Mpg491cqpQdOled => row(LOAD_MPG491CQPQDOLED, Fixed(MODES), Since(56, Full, V2), Fixed(SIZES_01236)),
            Mpg274urfQd => row(LOAD_MPG274URFQD, Fixed(MODES), Fixed(V2), Fixed(SIZES_01235)),
            Mpg275cqrxf => row(LOAD_MPG274URFQD, Fixed(MODES_ECO), Fixed(AlternateAdobe), Fixed(SIZES_01235)),
            Mpg325cqrxf => row(LOAD_MPG274URFQD, Fixed(MODES_ECO), Fixed(AlternateAdobe), Fixed(SIZES_01235)),
            Mpg345cqrQd => row(LOAD_MPG274URFQD, Fixed(MODES_ECO), Fixed(AlternateAdobe), Fixed(SIZES_01234)),
            Mag274qrfQdE2Mh => row(LOAD_MAG274QRFQDE2MH, Fixed(MODES), Fixed(V2), Fixed(SIZES_0123)),
            Mag275cqrfQdE2 => row(LOAD_MAG275CQRFQDE2, Fixed(MODES), Fixed(V2), Fixed(SIZES_01235)),
            Mag325cqrfQdE2 => row(LOAD_MAG325CQRFQDE2, Fixed(MODES), Fixed(V2), Fixed(SIZES_01235)),
            Mag322urdfe16 => row(LOAD_MAG322URDFE16, Fixed(MODES_P3), Fixed(DisplayP3), Fixed(SIZES_0123578)),
            Mag272urdfe16 => row(LOAD_MAG272URDFE16, Until(21, MODES_ECO, MODES_SRGB), Fixed(Eco), Fixed(SIZES_012357)),
            Mpg346cqrfx24 => row(LOAD_MPG346CQRFX24, Fixed(MODES_BASIC), Fixed(DisplayP3), Fixed(SIZES_01234)),
            Mpg274urdfwe16m => row(LOAD_MPG274URDFWE16M, Fixed(MODES), Fixed(V2), Fixed(SIZES_012357)),
            Mpg242rx60n => row(LOAD_MPG242RX60N, Fixed(MODES_SRGB), Fixed(Eco), Fixed(SIZES_01235)),
            Mpg271qrx => row(LOAD_MPG271QRX, Fixed(MODES), Fixed(V2), Since(21, SIZES_01235, SIZES_012357)),
            Mpg321urx => row(LOAD_MPG321URX, Fixed(MODES), Fixed(V2), Since(21, SIZES_01235, SIZES_0123578)),
            Mpg341cqpx => row(LOAD_MPG341CQPX, Fixed(MODES), Fixed(V2), Since(21, SIZES_01234, SIZES_0123478)),
            Mpg491cqpx => row(LOAD_MPG491CQPX, Fixed(MODES), Fixed(V2), Fixed(SIZES_0123678)),
            Mpg321curx => row(LOAD_MPG321CURX, Fixed(MODES), Fixed(V2), Fixed(SIZES_0123578)),
            Mpg322urx => row(LOAD_MPG322URX, Fixed(MODES), Fixed(V2), Fixed(SIZES_0123578)),
            Mpg272urx => row(LOAD_MPG272URX, Fixed(MODES), Fixed(V2), Fixed(SIZES_012357)),
            Mpg321urxw => row(LOAD_MPG321URXW, Fixed(MODES), Fixed(V2), Fixed(SIZES_0123578)),
        }
    }

    pub(super) fn ranges(self) -> Reads {
        self.row().reads
    }

    pub(super) fn modes(self, version: Option<u8>) -> Modes {
        self.row().modes.at(version)
    }

    pub(super) fn converter(self, version: u8) -> Converter {
        self.row().converter.at(Some(version))
    }

    pub(super) fn sizes(self, version: Option<u8>) -> Sizes {
        self.row().sizes.at(version)
    }
}

const MODES_ECO: Modes = &["user", "fps", "racing", "rts", "rpg", "reader", "cinema", "designer", "srgb", "eco"];
const SIZES_012: Sizes = &[(0, "Auto"), (1, "4:3"), (2, "16:9")];
const MODES_CALIBRATION: Modes = &["user", "fps", "racing", "rts", "rpg", "reader", "cinema", "designer", "srgb", "adobe_rgb", "display_p3", "eco", "calibration_1", "calibration_2", "calibration_3"];
const MODES_PREMIUM_CALIBRATION: Modes = &["premium_color", "user", "fps", "racing", "rts", "rpg", "reader", "cinema", "designer", "srgb", "adobe_rgb", "display_p3", "eco", "calibration_1", "calibration_2", "calibration_3"];
const SIZES_0123: Sizes = &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (3, "1:1")];
const SIZES_01235: Sizes = &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (3, "1:1"), (5, "16:10")];
const SIZES_01234: Sizes = &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (3, "1:1"), (4, "21:9")];
const MODES_WIDE_GAMUT: Modes = &["user", "fps", "racing", "rts", "rpg", "reader", "cinema", "designer", "srgb", "adobe_rgb", "display_p3", "eco"];
const SIZES_0125: Sizes = &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (5, "16:10")];
const SIZES_0123478: Sizes = &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (3, "1:1"), (4, "21:9"), (7, "24.5\""), (8, "27\"")];
const SIZES_01236: Sizes = &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (3, "1:1"), (6, "32:9")];
const MODES_P3: Modes = &["user", "fps", "racing", "rts", "rpg", "reader", "cinema", "designer", "srgb", "display_p3"];
const SIZES_0123578: Sizes = &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (3, "1:1"), (5, "16:10"), (7, "24.5\""), (8, "27\"")];
const MODES_SRGB: Modes = &["user", "fps", "racing", "rts", "rpg", "reader", "cinema", "designer", "srgb"];
const SIZES_012357: Sizes = &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (3, "1:1"), (5, "16:10"), (7, "24.5\"")];
const MODES_BASIC: Modes = &["user", "fps", "racing", "rts", "rpg", "reader", "cinema", "designer"];
const SIZES_0123678: Sizes = &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (3, "1:1"), (6, "32:9"), (7, "24.5\""), (8, "27\"")];

const LOAD_MPG273CQR: Reads = &[(0, READ_43_V0), (17, READ_43_V17), (49, READ_43_V49), (50, READ_43_V17)];
const LOAD_MPG273CQRXQD: Reads = &[(0, READ_44_V0), (17, READ_44_V17), (49, READ_44_V49), (50, READ_44_V17)];
const LOAD_MAG273CQR: Reads = &[(0, READ_49_V0), (17, READ_49_V17), (49, READ_49_V49), (50, READ_49_V17)];
const LOAD_MPG341QR: Reads = &[(0, READ_65_V0), (17, READ_65_V17), (49, READ_65_V49), (50, READ_65_V17)];
const LOAD_MPG321QRFQD: Reads = &[(0, READ_70_V0), (17, READ_70_V17), (49, READ_70_V49), (50, READ_70_V17), (54, READ_70_V54)];
const LOAD_MPG321URQD: Reads = &[(0, READ_71_V0), (17, READ_71_V17), (49, READ_71_V49), (50, READ_71_V17), (54, READ_71_V54)];
const LOAD_MAG401QR: Reads = &[(0, READ_91_V0), (17, READ_91_V17), (49, READ_91_V49), (50, READ_91_V17), (52, READ_91_V52)];
const LOAD_MAG321QRQD: Reads = &[(0, READ_94_V0), (17, READ_94_V17), (49, READ_94_V49), (50, READ_94_V17)];
const LOAD_MAG275CQRXF: Reads = &[(0, READ_95_V0), (17, READ_95_V17), (49, READ_95_V49), (50, READ_95_V17)];
const LOAD_MEG342CQDOLED: Reads = &[(0, READ_96_V0), (17, READ_96_V17), (49, READ_96_V49), (50, READ_96_V17), (59, READ_96_V59)];
const LOAD_MAG325CQRFQD: Reads = &[(0, READ_98_V0), (17, READ_98_V17), (49, READ_98_V49), (50, READ_98_V17)];
const LOAD_MAG323UPF: Reads = &[(0, READ_100_V0), (17, READ_100_V17), (49, READ_100_V49), (50, READ_100_V17)];
const LOAD_MAG274UPF: Reads = &[(0, READ_101_V0), (17, READ_101_V17), (49, READ_101_V49), (50, READ_101_V17)];
const LOAD_MAG341CQPQDOLED: Reads = &[(0, READ_105_V0), (17, READ_105_V17), (49, READ_105_V49), (50, READ_105_V17)];
const LOAD_MAG274QRFQDE2: Reads = &[(0, READ_106_V0), (17, READ_106_V17), (49, READ_106_V49), (50, READ_106_V17)];
const LOAD_MPG491CQPQDOLED: Reads = &[(0, READ_107_V0), (17, READ_107_V17), (49, READ_107_V49), (50, READ_107_V17)];
const LOAD_MPG274URFQD: Reads = &[(0, READ_109_V0), (17, READ_109_V17), (49, READ_109_V49), (50, READ_109_V17)];
const LOAD_MAG274QRFQDE2MH: Reads = &[(0, READ_118_V0), (17, READ_118_V17), (49, READ_118_V49), (50, READ_118_V17)];
const LOAD_MAG275CQRFQDE2: Reads = &[(0, READ_119_V0), (17, READ_119_V17), (49, READ_119_V49), (50, READ_119_V17)];
const LOAD_MAG325CQRFQDE2: Reads = &[(0, READ_123_V0), (17, READ_123_V17), (49, READ_123_V49), (50, READ_123_V17)];
const LOAD_MAG322URDFE16: Reads = &[(0, READ_129_V0), (17, READ_129_V17), (49, READ_129_V49), (50, READ_129_V17)];
const LOAD_MAG272URDFE16: Reads = &[(0, READ_130_V0), (17, READ_130_V17), (21, READ_129_V17), (49, READ_129_V49), (50, READ_129_V17)];
const LOAD_MPG346CQRFX24: Reads = &[(0, READ_131_V0), (17, READ_131_V17), (49, READ_131_V49), (50, READ_131_V17)];
const LOAD_MPG274URDFWE16M: Reads = &[(0, READ_132_V0), (17, READ_132_V17), (21, READ_132_V21), (49, READ_132_V49), (50, READ_132_V21)];
const LOAD_MPG242RX60N: Reads = &[(0, READ_134_V0), (17, READ_134_V17), (49, READ_134_V49), (50, READ_134_V17)];
const LOAD_MPG271QRX: Reads = &[(0, READ_110_V0), (17, READ_110_V17), (21, READ_110_V21), (49, READ_110_V49), (50, READ_110_V21)];
const LOAD_MPG321URX: Reads = &[(0, READ_110_V0), (17, READ_110_V17), (21, READ_111_V21), (49, READ_111_V49), (50, READ_111_V21)];
const LOAD_MPG341CQPX: Reads = &[(0, READ_117_V0), (17, READ_117_V17), (21, READ_117_V21), (49, READ_117_V49), (50, READ_117_V21)];
const LOAD_MPG491CQPX: Reads = &[(0, READ_124_V0), (17, READ_117_V21), (49, READ_117_V49), (50, READ_117_V21)];
const LOAD_MPG321CURX: Reads = &[(0, READ_125_V0), (17, READ_125_V17), (49, READ_125_V49), (50, READ_125_V17)];
const LOAD_MPG322URX: Reads = &[(0, READ_126_V0), (17, READ_126_V17), (49, READ_126_V49), (50, READ_126_V17)];
const LOAD_MPG272URX: Reads = &[(0, READ_127_V0), (17, READ_127_V17), (49, READ_127_V49), (50, READ_127_V17)];
const LOAD_MPG321URXW: Reads = &[(0, READ_125_V0), (17, READ_111_V21), (49, READ_111_V49), (50, READ_111_V21)];

const READ_43_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 102, 108, 103, 104, 105];
const READ_43_V17: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 102, 108, 103, 104, 105];
const READ_43_V49: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 102, 108, 103, 104, 105];
const READ_44_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 102, 108, 103, 104, 105];
const READ_44_V17: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 102, 108, 103, 104, 105];
const READ_44_V49: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 102, 108, 103, 104, 105];
const READ_49_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 107];
const READ_49_V17: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 107];
const READ_49_V49: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 107];
const READ_65_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 35, 98, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 102, 108, 103, 104, 105];
const READ_65_V17: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 35, 98, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 102, 108, 103, 104, 105];
const READ_65_V49: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 35, 98, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 102, 108, 103, 104, 105];
const READ_70_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 49, 24, 44, 45, 46, 47, 88, 39, 92, 93, 102, 108, 103, 104, 105, 107];
const READ_70_V17: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 49, 24, 44, 45, 46, 47, 88, 39, 92, 93, 102, 108, 103, 104, 105, 107];
const READ_70_V49: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 49, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 102, 108, 103, 104, 105, 107];
const READ_70_V54: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 114, 34, 37, 38, 36, 98, 110, 111, 25, 20, 49, 24, 44, 45, 46, 47, 88, 39, 92, 93, 102, 108, 103, 104, 105, 107];
const READ_71_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 49, 24, 44, 45, 46, 47, 88, 39, 92, 93, 102, 108, 103, 104, 105, 113];
const READ_71_V17: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 49, 24, 44, 45, 46, 47, 88, 39, 92, 93, 102, 108, 103, 104, 105, 113];
const READ_71_V49: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 49, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 102, 108, 103, 104, 105, 113];
const READ_71_V54: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 114, 34, 37, 38, 36, 98, 110, 111, 25, 20, 49, 24, 44, 45, 46, 47, 88, 39, 92, 93, 102, 108, 103, 104, 105, 113];
const READ_91_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 107];
const READ_91_V17: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 107];
const READ_91_V49: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 107];
const READ_91_V52: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 107];
const READ_94_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 107];
const READ_94_V17: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 107];
const READ_94_V49: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 107];
const READ_95_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 122];
const READ_95_V17: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 122];
const READ_95_V49: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 122];
const READ_96_V0: &[u16] = &[50, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 25, 20, 49, 24, 44, 45, 46, 47, 88, 39, 92, 93, 102, 108, 103, 104, 105, 113, 119, 120, 122];
const READ_96_V17: &[u16] = &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 25, 20, 49, 24, 44, 45, 46, 47, 88, 39, 92, 93, 102, 108, 103, 104, 105, 113, 119, 120, 122];
const READ_96_V49: &[u16] = &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 25, 20, 49, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 102, 108, 103, 104, 105, 113, 119, 120, 122];
const READ_96_V59: &[u16] = &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 144, 25, 20, 49, 24, 44, 45, 46, 47, 88, 39, 92, 93, 102, 108, 103, 104, 105, 113, 119, 120, 122, 149];
const READ_98_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 107, 122];
const READ_98_V17: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 107, 122];
const READ_98_V49: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 107, 122];
const READ_100_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 114, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 122];
const READ_100_V17: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 114, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 122];
const READ_100_V49: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 114, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 113, 122];
const READ_101_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 122];
const READ_101_V17: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 122];
const READ_101_V49: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 113, 122];
const READ_105_V0: &[u16] = &[50, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 122];
const READ_105_V17: &[u16] = &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 122];
const READ_105_V49: &[u16] = &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 113, 122];
const READ_106_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 122];
const READ_106_V17: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 122];
const READ_106_V49: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 122];
const READ_107_V0: &[u16] = &[50, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 122];
const READ_107_V17: &[u16] = &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 122];
const READ_107_V49: &[u16] = &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 113, 122];
const READ_109_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 122];
const READ_109_V17: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 122];
const READ_109_V49: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 122];
const READ_118_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 122];
const READ_118_V17: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 122];
const READ_118_V49: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 122];
const READ_119_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 106, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 122];
const READ_119_V17: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 106, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 122];
const READ_119_V49: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 106, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 122];
const READ_123_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 122];
const READ_123_V17: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 122];
const READ_123_V49: &[u16] = &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 122];
const READ_129_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 89, 93, 149, 153];
const READ_129_V17: &[u16] = &[50, 83, 150, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 89, 93, 149, 153];
const READ_129_V49: &[u16] = &[50, 83, 150, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 89, 93, 99, 149, 153];
const READ_130_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 149, 153];
const READ_130_V17: &[u16] = &[50, 83, 150, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 149, 153];
const READ_131_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 122];
const READ_131_V17: &[u16] = &[50, 83, 150, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 122];
const READ_131_V49: &[u16] = &[50, 83, 150, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 113, 122];
const READ_132_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 114, 155, 156, 121, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 153];
const READ_132_V17: &[u16] = &[50, 83, 150, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 114, 155, 156, 121, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 153];
const READ_132_V21: &[u16] = &[50, 83, 150, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 114, 155, 156, 201, 121, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 153];
const READ_132_V49: &[u16] = &[50, 83, 150, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 114, 155, 156, 201, 121, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 119, 120, 122, 153];
const READ_134_V0: &[u16] = &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 157, 158, 159, 160, 161, 162, 163, 34, 37, 38, 36, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 89, 93, 105, 119, 120, 122, 149];
const READ_134_V17: &[u16] = &[50, 83, 150, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 157, 158, 159, 160, 161, 162, 163, 34, 37, 38, 36, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 89, 93, 105, 119, 120, 122, 149];
const READ_134_V49: &[u16] = &[50, 83, 150, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 157, 158, 159, 160, 161, 162, 163, 34, 37, 38, 36, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 89, 93, 99, 105, 119, 120, 122, 149];
const READ_110_V0: &[u16] = &[50, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122];
const READ_110_V17: &[u16] = &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122];
const READ_110_V21: &[u16] = &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 119, 120, 122, 149];
const READ_110_V49: &[u16] = &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 113, 119, 120, 122, 149];
const READ_111_V21: &[u16] = &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149];
const READ_111_V49: &[u16] = &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 119, 120, 122, 149];
const READ_117_V0: &[u16] = &[50, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 122];
const READ_117_V17: &[u16] = &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 122];
const READ_117_V21: &[u16] = &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 122, 149];
const READ_117_V49: &[u16] = &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 113, 122, 149];
const READ_124_V0: &[u16] = &[50, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 122, 149];
const READ_125_V0: &[u16] = &[50, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149];
const READ_125_V17: &[u16] = &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149];
const READ_125_V49: &[u16] = &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 119, 120, 122, 149];
const READ_126_V0: &[u16] = &[50, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 13, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149];
const READ_126_V17: &[u16] = &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 13, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149];
const READ_126_V49: &[u16] = &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 13, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 119, 120, 122, 149];
const READ_127_V0: &[u16] = &[50, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 13, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 151, 152, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149];
const READ_127_V17: &[u16] = &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 13, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 151, 152, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149];
const READ_127_V49: &[u16] = &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 13, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 151, 152, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 119, 120, 122, 149];

// GetModeList uses literal HDR (not sRGB) for index 8 on some older pages.
const MODES_HDR: Modes = &["user", "fps", "racing", "rts", "rpg", "reader", "cinema", "designer", "hdr_mode"];
const MODES_RGB: Modes = &["user", "fps", "racing", "rts", "rpg", "reader", "cinema", "designer", "srgb", "adobe_rgb", "display_p3"];
const MODES_PREMIUM_RGB: Modes = &["premium_color", "user", "fps", "racing", "rts", "rpg", "reader", "cinema", "designer", "srgb", "adobe_rgb", "display_p3"];
const MODES_P3_ECO: Modes = &["user", "fps", "racing", "rts", "rpg", "reader", "cinema", "designer", "srgb", "display_p3", "eco"];

// ScreenSizeItemConverter.Convert indexes ScreenSizeItemList directly until
// CheckModelHasToConvert (among these models only MAG274QRX from V61).
const LEGACY: Sizes = &[(0, "19\""), (1, "24\""), (2, "4:3"), (3, "16:9")];
const ULTRA: Sizes = &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (3, "21:9"), (4, "1:1")];
const WIDE: Sizes = &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (3, "21:9")];

const LOAD_MPG27C: Reads = &[
    (0, &[50, 1, 9, 3, 7, 27, 8, 30, 10, 2, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 25, 20, 49, 24, 44, 45, 46, 47]),
    (16, &[50, 1, 9, 3, 7, 27, 8, 30, 10, 2, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 61, 25, 20, 49, 24, 44, 45, 46, 47]),
    (17, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 2, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 61, 25, 20, 49, 24, 44, 45, 46, 47]),
    (49, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 2, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 61, 25, 20, 49, 24, 44, 45, 46, 47, 99]),
    (50, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 2, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 61, 25, 20, 49, 24, 44, 45, 46, 47]),
];

const LOAD_MPG27CQ: Reads = &[
    (0, &[50, 1, 9, 3, 7, 27, 8, 30, 10, 2, 6, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 49, 24, 44, 45, 46, 47]),
    (17, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 2, 6, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 49, 24, 44, 45, 46, 47]),
    (49, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 2, 6, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 49, 24, 44, 45, 46, 47, 99]),
    (50, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 2, 6, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 49, 24, 44, 45, 46, 47]),
];

const LOAD_MAG241C: Reads = &[
    (0, &[50, 1, 9, 3, 7, 27, 8, 30, 10, 2, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 61, 25, 20, 24, 44, 45, 46, 47]),
    (17, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 2, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 61, 25, 20, 24, 44, 45, 46, 47]),
    (49, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 2, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 61, 25, 20, 24, 44, 45, 46, 47, 99]),
    (50, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 2, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 61, 25, 20, 24, 44, 45, 46, 47]),
];

const LOAD_MAG271CQR: Reads = &[
    (0, &[50, 1, 9, 3, 7, 27, 8, 30, 10, 2, 6, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 24, 44, 45, 46, 47]),
    (17, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 2, 6, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 24, 44, 45, 46, 47]),
    (49, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 2, 6, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 24, 44, 45, 46, 47, 99]),
    (50, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 2, 6, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 24, 44, 45, 46, 47]),
];

const LOAD_MAG321CURV: Reads = &[
    (0, &[50, 1, 9, 3, 7, 27, 8, 30, 6, 77, 12, 15, 5, 13, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 24, 44, 45, 46, 47]),
    (17, &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 6, 77, 12, 15, 5, 13, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 24, 44, 45, 46, 47]),
    (49, &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 6, 77, 12, 15, 5, 13, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 24, 44, 45, 46, 47, 99]),
    (50, &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 6, 77, 12, 15, 5, 13, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 24, 44, 45, 46, 47]),
];

const LOAD_MAG271R: Reads = &[
    (0, &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 61, 25, 20, 24, 44, 45, 46, 47]),
    (17, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 61, 25, 20, 24, 44, 45, 46, 47]),
    (49, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 61, 25, 20, 24, 44, 45, 46, 47, 99]),
    (50, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 61, 25, 20, 24, 44, 45, 46, 47]),
];

const LOAD_MAG322CQRV: Reads = &[
    (0, &[50, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 24, 44, 45, 46, 47]),
    (17, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 24, 44, 45, 46, 47]),
    (49, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 24, 44, 45, 46, 47, 99]),
    (50, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 24, 44, 45, 46, 47]),
];

const LOAD_MPG341CQR: Reads = &[
    (0, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 79, 80, 81, 82, 25, 20, 49, 24, 44, 45, 46, 47]),
    (49, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 79, 80, 81, 82, 25, 20, 49, 24, 44, 45, 46, 47, 99]),
    (50, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 79, 80, 81, 82, 25, 20, 49, 24, 44, 45, 46, 47]),
];

const LOAD_MPG341CQRV: Reads = &[
    (0, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 49, 24, 44, 45, 46, 47]),
    (49, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 49, 24, 44, 45, 46, 47, 99]),
    (50, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 36, 35, 25, 20, 49, 24, 44, 45, 46, 47]),
];

const LOAD_MAG251RX: Reads = &[
    (0, &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 89]),
    (17, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 89]),
    (49, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 99]),
    (50, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47]),
];

const LOAD_MAG271QR: Reads = &[
    (0, &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47]),
    (17, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47]),
    (49, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 99]),
    (50, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47]),
];

const LOAD_MAG270CR: Reads = &[
    (0, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47]),
    (49, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 99]),
    (50, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47]),
];

const LOAD_MAG274: Reads = &[
    (0, &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92]),
    (17, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92]),
    (49, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 99]),
    (50, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92]),
];

const LOAD_MPG343CQR: Reads = &[
    (0, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 94, 95, 96, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 80, 98, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93]),
    (49, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 94, 95, 96, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 80, 98, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99]),
    (50, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 94, 95, 96, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 80, 98, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93]),
];

const LOAD_MAG274QRF: Reads = &[
    (0, &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93]),
    (17, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93]),
    (49, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99]),
    (50, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93]),
];

const LOAD_AG321CQR: Reads = &[
    (0, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 80, 25, 20, 24, 44, 45, 46, 47]),
    (49, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 80, 25, 20, 24, 44, 45, 46, 47, 99]),
    (50, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 80, 25, 20, 24, 44, 45, 46, 47]),
];

const LOAD_MAG324CP: Reads = &[
    (0, &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105]),
    (17, &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105]),
    (49, &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105]),
    (50, &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105]),
];

const LOAD_PAG304CR2: Reads = &[
    (0, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 80, 98, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92]),
    (49, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 80, 98, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 99]),
    (50, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 6, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 80, 98, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92]),
];

const LOAD_MAG245R: Reads = &[
    (0, &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93]),
    (17, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93]),
    (49, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99]),
    (50, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93]),
];

const LOAD_MAG301CR3: Reads = &[
    (0, &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 99]),
    (17, &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 99]),
];

const LOAD_MAG274R2: Reads = &[
    (0, &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92]),
    (17, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92]),
    (48, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93]),
    (49, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99]),
    (50, &[50, 83, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93]),
];

const LOAD_MAG274QRX: Reads = &[
    (0, &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105]),
    (17, &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105]),
    (49, &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105]),
    (50, &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105]),
];

const LOAD_MAG245R2: Reads = &[
    (0, &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 107]),
    (17, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 107]),
    (49, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 107]),
    (50, &[50, 64, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 107]),
];

const LOAD_MAG281URF: Reads = &[
    (0, &[50, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113]),
    (17, &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113]),
    (49, &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 113]),
    (50, &[50, 83, 65, 1, 9, 3, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 34, 37, 38, 36, 98, 110, 111, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113]),
];
