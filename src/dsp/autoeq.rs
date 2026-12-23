//! Zero-copy static AutoEq parametric headphone correction database.
//!
//! Lives entirely in `.rodata` (`0 Bytes` heap allocation, instant `O(1)` lookup). Curves follow
//! the AutoEq Harman Over-Ear / In-Ear target compensation with pre-computed negative preamp
//! headroom so enabling any headphone profile never clips.

use super::biquad::FilterKind::{self, HighShelf, LowShelf, Peaking};

pub struct AutoEqNode {
    pub kind: FilterKind,
    pub freq_hz: f32,
    pub gain_db: f32,
    pub q: f32,
}

pub struct AutoEqProfile {
    pub name: &'static str,
    pub preamp_db: f32,
    pub nodes: &'static [AutoEqNode],
}

const fn node(kind: FilterKind, freq_hz: f32, gain_db: f32, q: f32) -> AutoEqNode {
    AutoEqNode { kind, freq_hz, gain_db, q }
}

pub const AUTOEQ_PROFILES: &[AutoEqProfile] = &[
    AutoEqProfile { name: "Ninguno (respuesta natural)", preamp_db: 0.0, nodes: &[] },
    // ---- Apple ----
    AutoEqProfile {
        name: "Apple AirPods Pro (2ª gen)",
        preamp_db: -3.2,
        nodes: &[
            node(LowShelf, 95.0, 1.4, 0.71),
            node(Peaking, 480.0, 1.6, 1.4),
            node(Peaking, 1850.0, -1.8, 1.7),
            node(Peaking, 3300.0, 2.9, 2.0),
            node(Peaking, 5800.0, -2.5, 2.6),
            node(HighShelf, 9500.0, 2.2, 0.71),
        ],
    },
    AutoEqProfile {
        name: "Apple AirPods Pro (1ª gen)",
        preamp_db: -4.2,
        nodes: &[
            node(LowShelf, 85.0, 2.8, 0.71),
            node(Peaking, 620.0, -1.9, 1.3),
            node(Peaking, 1600.0, -2.4, 1.6),
            node(Peaking, 3200.0, 3.8, 1.8),
            node(HighShelf, 8800.0, 2.6, 0.71),
        ],
    },
    AutoEqProfile {
        name: "Apple AirPods (3ª gen)",
        preamp_db: -5.4,
        nodes: &[
            node(LowShelf, 70.0, 5.2, 0.71),
            node(Peaking, 210.0, -2.8, 1.2),
            node(Peaking, 2100.0, -2.6, 1.5),
            node(Peaking, 4100.0, 2.5, 2.1),
            node(HighShelf, 9200.0, 1.8, 0.71),
        ],
    },
    AutoEqProfile {
        name: "Apple AirPods Max",
        preamp_db: -3.8,
        nodes: &[
            node(LowShelf, 90.0, -1.6, 0.71),
            node(Peaking, 340.0, 2.1, 1.3),
            node(Peaking, 2200.0, 3.5, 1.9),
            node(Peaking, 4600.0, 2.4, 2.4),
            node(HighShelf, 9800.0, -1.5, 0.71),
        ],
    },
    AutoEqProfile {
        name: "Apple EarPods",
        preamp_db: -6.0,
        nodes: &[
            node(LowShelf, 75.0, 5.8, 0.71),
            node(Peaking, 185.0, -3.4, 1.1),
            node(Peaking, 2350.0, -3.2, 1.6),
            node(Peaking, 4800.0, 2.1, 2.2),
            node(HighShelf, 9500.0, 2.4, 0.71),
        ],
    },
    // ---- Sony ----
    AutoEqProfile {
        name: "Sony WH-1000XM5",
        preamp_db: -4.5,
        nodes: &[
            node(LowShelf, 115.0, -4.2, 0.71),
            node(Peaking, 260.0, -2.8, 1.3),
            node(Peaking, 1350.0, 2.1, 1.5),
            node(Peaking, 2850.0, 4.1, 1.9),
            node(Peaking, 5400.0, -2.1, 2.8),
            node(HighShelf, 9500.0, 2.3, 0.71),
        ],
    },
    AutoEqProfile {
        name: "Sony WH-1000XM4",
        preamp_db: -4.8,
        nodes: &[
            node(LowShelf, 120.0, -4.6, 0.71),
            node(Peaking, 240.0, -3.1, 1.2),
            node(Peaking, 1500.0, 2.4, 1.4),
            node(Peaking, 2700.0, 4.4, 2.0),
            node(HighShelf, 8200.0, 3.1, 0.71),
        ],
    },
    AutoEqProfile {
        name: "Sony WF-1000XM5",
        preamp_db: -3.4,
        nodes: &[
            node(LowShelf, 105.0, -1.8, 0.71),
            node(Peaking, 420.0, 1.4, 1.3),
            node(Peaking, 2400.0, 2.8, 1.7),
            node(Peaking, 4900.0, 3.1, 2.3),
            node(HighShelf, 9600.0, 1.6, 0.71),
        ],
    },
    AutoEqProfile {
        name: "Sony MDR-7506",
        preamp_db: -4.4,
        nodes: &[
            node(LowShelf, 80.0, 3.6, 0.71),
            node(Peaking, 210.0, -1.8, 1.3),
            node(Peaking, 3100.0, -4.1, 1.9),
            node(Peaking, 5200.0, -2.9, 2.5),
            node(HighShelf, 10000.0, -1.6, 0.71),
        ],
    },
    // ---- Samsung & Xiaomi / Redmi ----
    AutoEqProfile {
        name: "Samsung Galaxy Buds2 Pro",
        preamp_db: -2.6,
        nodes: &[
            node(LowShelf, 95.0, -1.1, 0.71),
            node(Peaking, 1450.0, 1.5, 1.6),
            node(Peaking, 3100.0, -2.1, 2.1),
            node(Peaking, 6800.0, -2.4, 2.8),
            node(HighShelf, 10500.0, 2.0, 0.71),
        ],
    },
    AutoEqProfile {
        name: "Samsung Galaxy Buds3 Pro",
        preamp_db: -2.8,
        nodes: &[
            node(LowShelf, 100.0, -1.6, 0.71),
            node(Peaking, 460.0, 1.3, 1.4),
            node(Peaking, 2900.0, -1.8, 2.0),
            node(Peaking, 7200.0, -2.6, 2.6),
            node(HighShelf, 11000.0, 1.8, 0.71),
        ],
    },
    AutoEqProfile {
        name: "Samsung Galaxy Buds FE",
        preamp_db: -3.2,
        nodes: &[
            node(LowShelf, 105.0, -2.4, 0.71),
            node(Peaking, 1800.0, 1.9, 1.5),
            node(Peaking, 3800.0, -2.2, 2.2),
            node(HighShelf, 9200.0, 2.6, 0.71),
        ],
    },
    AutoEqProfile {
        name: "Xiaomi Redmi Buds 5 Pro",
        preamp_db: -3.8,
        nodes: &[
            node(LowShelf, 115.0, -3.6, 0.71),
            node(Peaking, 280.0, -1.9, 1.3),
            node(Peaking, 2100.0, 3.2, 1.6),
            node(Peaking, 5400.0, -2.4, 2.5),
            node(HighShelf, 9600.0, 2.1, 0.71),
        ],
    },
    AutoEqProfile {
        name: "Xiaomi Redmi Buds 4 Pro",
        preamp_db: -3.5,
        nodes: &[
            node(LowShelf, 110.0, -3.1, 0.71),
            node(Peaking, 1950.0, 2.8, 1.6),
            node(Peaking, 4800.0, -2.1, 2.3),
            node(HighShelf, 9400.0, 2.4, 0.71),
        ],
    },
    // ---- Sennheiser / Beyerdynamic / Audio-Technica ----
    AutoEqProfile {
        name: "Sennheiser HD 600",
        preamp_db: -5.2,
        nodes: &[
            node(LowShelf, 75.0, 5.0, 0.71),
            node(Peaking, 210.0, -1.6, 1.1),
            node(Peaking, 3200.0, -2.2, 2.1),
            node(Peaking, 5600.0, -1.8, 2.6),
            node(HighShelf, 10500.0, 1.5, 0.71),
        ],
    },
    AutoEqProfile {
        name: "Sennheiser HD 650 / HD 6XX",
        preamp_db: -5.0,
        nodes: &[
            node(LowShelf, 70.0, 4.8, 0.71),
            node(Peaking, 195.0, -2.2, 1.1),
            node(Peaking, 2400.0, 1.6, 1.8),
            node(Peaking, 4600.0, 2.1, 2.2),
            node(HighShelf, 9500.0, 2.0, 0.71),
        ],
    },
    AutoEqProfile {
        name: "Sennheiser HD 560S",
        preamp_db: -4.2,
        nodes: &[
            node(LowShelf, 68.0, 3.9, 0.71),
            node(Peaking, 1800.0, -1.4, 1.7),
            node(Peaking, 4450.0, -4.1, 3.0),
            node(HighShelf, 9800.0, -1.2, 0.71),
        ],
    },
    AutoEqProfile {
        name: "Sennheiser Momentum 4",
        preamp_db: -4.0,
        nodes: &[
            node(LowShelf, 105.0, -4.2, 0.71),
            node(Peaking, 360.0, 1.8, 1.3),
            node(Peaking, 2300.0, 3.4, 1.7),
            node(Peaking, 5800.0, -2.0, 2.5),
        ],
    },
    AutoEqProfile {
        name: "Beyerdynamic DT 770 Pro",
        preamp_db: -4.5,
        nodes: &[
            node(LowShelf, 85.0, -1.8, 0.71),
            node(Peaking, 220.0, 3.6, 1.8),
            node(Peaking, 3800.0, 2.4, 2.1),
            node(Peaking, 6200.0, -4.2, 3.2),
            node(Peaking, 8600.0, -5.4, 3.4),
        ],
    },
    AutoEqProfile {
        name: "Beyerdynamic DT 990 Pro",
        preamp_db: -5.2,
        nodes: &[
            node(LowShelf, 65.0, 4.6, 0.71),
            node(Peaking, 185.0, -2.6, 1.2),
            node(Peaking, 5900.0, -4.4, 3.0),
            node(Peaking, 8500.0, -6.2, 3.2),
        ],
    },
    AutoEqProfile {
        name: "Audio-Technica ATH-M50x",
        preamp_db: -4.2,
        nodes: &[
            node(LowShelf, 95.0, -1.9, 0.71),
            node(Peaking, 155.0, -2.8, 1.5),
            node(Peaking, 410.0, 3.4, 1.6),
            node(Peaking, 2400.0, 2.6, 1.9),
            node(Peaking, 4900.0, -3.1, 2.6),
            node(HighShelf, 9600.0, -2.2, 0.71),
        ],
    },
    // ---- Bose / JBL / Anker / Nothing / HyperX / IEMs ----
    AutoEqProfile {
        name: "Bose QuietComfort Ultra / QC45",
        preamp_db: -3.6,
        nodes: &[
            node(LowShelf, 110.0, -2.6, 0.71),
            node(Peaking, 340.0, 1.5, 1.4),
            node(Peaking, 2100.0, 2.8, 1.8),
            node(Peaking, 5600.0, -3.2, 2.5),
            node(HighShelf, 9800.0, -1.8, 0.71),
        ],
    },
    AutoEqProfile {
        name: "JBL Tune 760NC / 770NC",
        preamp_db: -3.4,
        nodes: &[
            node(LowShelf, 90.0, -2.1, 0.71),
            node(Peaking, 260.0, 1.8, 1.4),
            node(Peaking, 2600.0, 2.9, 1.9),
            node(Peaking, 5200.0, -2.6, 2.4),
        ],
    },
    AutoEqProfile {
        name: "Anker Soundcore Space Q45",
        preamp_db: -4.2,
        nodes: &[
            node(LowShelf, 115.0, -3.8, 0.71),
            node(Peaking, 420.0, 2.4, 1.3),
            node(Peaking, 2200.0, 3.6, 1.8),
            node(Peaking, 6100.0, -3.4, 2.6),
        ],
    },
    AutoEqProfile {
        name: "Moondrop Chu II / Aria",
        preamp_db: -2.4,
        nodes: &[
            node(LowShelf, 90.0, -1.4, 0.71),
            node(Peaking, 1600.0, 1.4, 1.6),
            node(Peaking, 3400.0, -1.9, 2.2),
            node(Peaking, 6400.0, -2.1, 2.8),
            node(HighShelf, 10500.0, 1.8, 0.71),
        ],
    },
    AutoEqProfile {
        name: "Truthear ZERO:RED / Hexa",
        preamp_db: -2.2,
        nodes: &[
            node(LowShelf, 85.0, 1.6, 0.71),
            node(Peaking, 1400.0, -1.1, 1.7),
            node(Peaking, 3100.0, 1.4, 2.1),
            node(HighShelf, 10000.0, 1.5, 0.71),
        ],
    },
    AutoEqProfile {
        name: "KZ ZS10 Pro / Castor",
        preamp_db: -3.6,
        nodes: &[
            node(LowShelf, 110.0, -2.8, 0.71),
            node(Peaking, 750.0, 2.2, 1.3),
            node(Peaking, 2400.0, -3.4, 2.0),
            node(Peaking, 4900.0, -3.8, 2.6),
            node(Peaking, 8200.0, -3.2, 3.0),
        ],
    },
    AutoEqProfile {
        name: "Nothing Ear (2)",
        preamp_db: -3.1,
        nodes: &[
            node(LowShelf, 105.0, -2.2, 0.71),
            node(Peaking, 520.0, 1.6, 1.4),
            node(Peaking, 2600.0, 2.5, 1.9),
            node(Peaking, 5800.0, -2.8, 2.6),
        ],
    },
    AutoEqProfile {
        name: "HyperX Cloud II",
        preamp_db: -3.8,
        nodes: &[
            node(LowShelf, 90.0, -1.6, 0.71),
            node(Peaking, 250.0, 2.8, 1.6),
            node(Peaking, 3600.0, 2.9, 1.9),
            node(Peaking, 6100.0, -3.8, 2.8),
            node(Peaking, 8900.0, -4.1, 3.1),
        ],
    },
    // ---- Measured profiles from the AutoEq project (Jaakko Pasanen, MIT), by who measured them.
    // Always added at the end: the chosen profile is saved by its position.
    // Rtings on HMS II.3
    AutoEqProfile {
        name: "Apple AirPods (2ª gen)",
        preamp_db: -6.1,
        nodes: &[
            node(LowShelf, 105.0, 5.8, 0.7),
            node(Peaking, 5446.0, -6.5, 0.18),
            node(Peaking, 2138.0, 8.3, 0.3),
            node(Peaking, 89.0, 1.5, 0.98),
            node(Peaking, 2124.0, -6.3, 1.11),
            node(HighShelf, 10000.0, -2.5, 0.7),
            node(Peaking, 4173.0, 1.4, 2.74),
            node(Peaking, 5484.0, -1.6, 6.0),
            node(Peaking, 2846.0, -0.9, 4.81),
            node(Peaking, 240.0, 0.2, 1.68),
        ],
    },
    // Rtings on Bruel & Kjaer 5128
    AutoEqProfile {
        name: "Apple AirPods 4",
        preamp_db: -6.4,
        nodes: &[
            node(LowShelf, 105.0, 11.4, 0.7),
            node(Peaking, 4622.0, 6.0, 1.39),
            node(Peaking, 49.0, -11.7, 0.39),
            node(Peaking, 1277.0, -2.6, 0.86),
            node(Peaking, 3036.0, 4.1, 2.43),
            node(HighShelf, 10000.0, -1.9, 0.7),
            node(Peaking, 354.0, -1.4, 1.5),
            node(Peaking, 176.0, 1.5, 2.04),
            node(Peaking, 618.0, 1.0, 2.35),
            node(Peaking, 106.0, -0.9, 2.47),
        ],
    },
    // Rtings on Bruel & Kjaer 5128
    AutoEqProfile {
        name: "Anker Soundcore Liberty 4 NC",
        preamp_db: -2.5,
        nodes: &[
            node(LowShelf, 105.0, -6.6, 0.7),
            node(Peaking, 579.0, 2.4, 0.94),
            node(Peaking, 105.0, -2.1, 0.87),
            node(Peaking, 5504.0, -20.0, 0.77),
            node(Peaking, 4778.0, 17.4, 0.67),
            node(HighShelf, 10000.0, 2.4, 0.7),
            node(Peaking, 1229.0, 0.3, 2.48),
            node(Peaking, 45.0, 0.3, 2.07),
            node(Peaking, 258.0, -0.1, 1.5),
            node(Peaking, 71.0, -0.3, 2.62),
        ],
    },
    // oratory1990
    AutoEqProfile {
        name: "Anker Soundcore Life Q30",
        preamp_db: -6.3,
        nodes: &[
            node(LowShelf, 105.0, -4.8, 0.7),
            node(Peaking, 121.0, -5.4, 0.9),
            node(Peaking, 567.0, 5.6, 0.83),
            node(Peaking, 3625.0, 5.9, 3.15),
            node(Peaking, 497.0, -9.2, 2.5),
            node(HighShelf, 10000.0, -9.5, 0.7),
            node(Peaking, 7428.0, 2.5, 1.17),
            node(Peaking, 2469.0, -1.2, 3.11),
            node(Peaking, 33.0, 1.2, 2.8),
            node(Peaking, 52.0, -1.0, 2.47),
        ],
    },
    // oratory1990
    AutoEqProfile {
        name: "Beats Studio3 Wireless",
        preamp_db: -6.9,
        nodes: &[
            node(LowShelf, 105.0, 7.7, 0.7),
            node(Peaking, 327.0, -5.9, 1.56),
            node(Peaking, 5209.0, 6.7, 2.64),
            node(Peaking, 68.0, -8.1, 0.78),
            node(Peaking, 1978.0, 4.3, 2.19),
            node(HighShelf, 10000.0, -2.5, 0.7),
            node(Peaking, 3257.0, -1.9, 4.42),
            node(Peaking, 666.0, 1.5, 2.52),
            node(Peaking, 6665.0, 1.5, 3.92),
            node(Peaking, 428.0, -1.1, 4.35),
        ],
    },
    // Rtings on Bruel & Kjaer 5128
    AutoEqProfile {
        name: "Beats Studio Pro",
        preamp_db: -3.8,
        nodes: &[
            node(LowShelf, 105.0, -3.1, 0.7),
            node(Peaking, 8990.0, -5.1, 2.02),
            node(Peaking, 304.0, 3.8, 0.85),
            node(Peaking, 1720.0, -3.0, 1.19),
            node(Peaking, 67.0, 6.0, 2.55),
            node(HighShelf, 10000.0, 0.5, 0.7),
            node(Peaking, 5052.0, 3.7, 4.43),
            node(Peaking, 3394.0, -2.5, 5.33),
            node(Peaking, 6509.0, -2.0, 5.62),
            node(Peaking, 734.0, 0.7, 3.38),
        ],
    },
    // oratory1990
    AutoEqProfile {
        name: "Beats Studio Buds",
        preamp_db: -4.3,
        nodes: &[
            node(LowShelf, 105.0, -2.2, 0.7),
            node(Peaking, 1819.0, -4.7, 0.74),
            node(Peaking, 145.0, 3.3, 0.23),
            node(Peaking, 6271.0, 4.8, 1.67),
            node(Peaking, 568.0, -2.4, 1.88),
            node(HighShelf, 10000.0, 0.3, 0.7),
            node(Peaking, 3619.0, 2.3, 4.81),
            node(Peaking, 2771.0, -1.7, 3.92),
            node(Peaking, 68.0, 0.8, 1.75),
            node(Peaking, 127.0, -0.8, 1.91),
        ],
    },
    // Rtings on HMS II.3
    AutoEqProfile {
        name: "Beats Studio Buds +",
        preamp_db: -3.8,
        nodes: &[
            node(LowShelf, 105.0, 10.6, 0.7),
            node(Peaking, 702.0, 5.2, 0.41),
            node(Peaking, 1352.0, -7.5, 0.72),
            node(Peaking, 195.0, 2.1, 0.8),
            node(Peaking, 42.0, -11.0, 0.47),
            node(HighShelf, 10000.0, -3.1, 0.7),
            node(Peaking, 6487.0, -4.4, 6.0),
            node(Peaking, 9846.0, -2.1, 2.19),
            node(Peaking, 3674.0, 1.9, 4.28),
            node(Peaking, 918.0, 1.1, 4.94),
        ],
    },
    // Rtings on HMS II.3
    AutoEqProfile {
        name: "Beats Solo3 Wireless",
        preamp_db: -5.7,
        nodes: &[
            node(LowShelf, 105.0, 0.3, 0.7),
            node(Peaking, 729.0, 6.7, 0.99),
            node(Peaking, 180.0, -4.1, 0.35),
            node(Peaking, 10000.0, -2.9, 0.62),
            node(Peaking, 401.0, 2.3, 1.49),
            node(HighShelf, 10000.0, 1.4, 0.7),
            node(Peaking, 3166.0, -2.5, 2.75),
            node(Peaking, 4221.0, 2.7, 5.99),
            node(Peaking, 2064.0, 1.0, 3.31),
            node(Peaking, 8543.0, -0.9, 3.16),
        ],
    },
    // Rtings on Bruel & Kjaer 5128
    AutoEqProfile {
        name: "Beats Solo 4",
        preamp_db: -2.7,
        nodes: &[
            node(LowShelf, 105.0, 1.4, 0.7),
            node(Peaking, 920.0, 3.4, 0.19),
            node(Peaking, 3842.0, -5.2, 1.98),
            node(Peaking, 1054.0, -4.7, 0.97),
            node(Peaking, 7703.0, -2.0, 0.67),
            node(HighShelf, 10000.0, 2.7, 0.7),
            node(Peaking, 75.0, -1.4, 2.28),
            node(Peaking, 9444.0, -1.1, 2.03),
            node(Peaking, 137.0, 0.7, 2.0),
            node(Peaking, 51.0, 1.3, 4.12),
        ],
    },
    // oratory1990
    AutoEqProfile {
        name: "Beats Solo Pro",
        preamp_db: -2.1,
        nodes: &[
            node(LowShelf, 105.0, -2.0, 0.7),
            node(Peaking, 332.0, 1.9, 0.5),
            node(Peaking, 3735.0, -4.7, 0.44),
            node(Peaking, 2106.0, 5.4, 1.58),
            node(Peaking, 5816.0, 5.0, 3.86),
            node(HighShelf, 10000.0, -1.5, 0.7),
            node(Peaking, 58.0, -0.4, 1.36),
            node(Peaking, 31.0, 0.4, 1.68),
            node(Peaking, 163.0, 0.7, 3.66),
            node(Peaking, 233.0, -0.4, 2.45),
        ],
    },
    // Rtings on Bruel & Kjaer 5128
    AutoEqProfile {
        name: "Beats Solo Buds",
        preamp_db: -6.3,
        nodes: &[
            node(LowShelf, 105.0, -0.2, 0.7),
            node(Peaking, 425.0, 4.1, 1.19),
            node(Peaking, 1890.0, -4.9, 0.8),
            node(Peaking, 155.0, 2.2, 1.43),
            node(Peaking, 42.0, -1.6, 1.25),
            node(HighShelf, 10000.0, 6.3, 0.7),
            node(Peaking, 8413.0, 2.0, 3.52),
            node(Peaking, 4999.0, -1.6, 5.02),
            node(Peaking, 2837.0, -0.6, 4.4),
            node(Peaking, 839.0, -0.2, 1.59),
        ],
    },
    // Rtings on HMS II.3
    AutoEqProfile {
        name: "Beats Fit Pro",
        preamp_db: -2.3,
        nodes: &[
            node(LowShelf, 105.0, 1.8, 0.7),
            node(Peaking, 313.0, 2.3, 0.84),
            node(Peaking, 5866.0, -4.4, 4.07),
            node(Peaking, 2445.0, -2.7, 2.06),
            node(Peaking, 40.0, -3.7, 0.92),
            node(HighShelf, 10000.0, 1.0, 0.7),
            node(Peaking, 1263.0, -1.4, 2.35),
            node(Peaking, 4035.0, 1.8, 4.11),
            node(Peaking, 5017.0, -1.4, 6.0),
            node(Peaking, 942.0, 0.7, 4.33),
        ],
    },
    // Rtings on HMS II.3
    AutoEqProfile {
        name: "Beats Flex",
        preamp_db: -6.3,
        nodes: &[
            node(LowShelf, 105.0, -5.0, 0.7),
            node(Peaking, 3827.0, 5.8, 1.86),
            node(Peaking, 168.0, -2.4, 1.04),
            node(Peaking, 1260.0, -3.7, 2.62),
            node(Peaking, 5114.0, 3.5, 3.66),
            node(HighShelf, 10000.0, -5.5, 0.7),
            node(Peaking, 746.0, 1.2, 1.8),
            node(Peaking, 988.0, -1.2, 4.1),
            node(Peaking, 7408.0, 1.9, 5.43),
            node(Peaking, 287.0, -0.5, 3.23),
        ],
    },
    // oratory1990
    AutoEqProfile {
        name: "Beats Powerbeats Pro",
        preamp_db: -6.4,
        nodes: &[
            node(LowShelf, 105.0, -0.8, 0.7),
            node(Peaking, 6596.0, 6.1, 2.51),
            node(Peaking, 2703.0, -4.4, 2.8),
            node(Peaking, 1362.0, -2.1, 1.94),
            node(Peaking, 3607.0, 3.7, 4.72),
            node(HighShelf, 10000.0, 3.7, 0.7),
            node(Peaking, 143.0, -1.2, 1.56),
            node(Peaking, 374.0, 0.7, 1.21),
            node(Peaking, 4688.0, -2.2, 6.0),
            node(Peaking, 60.0, 0.4, 1.34),
        ],
    },
    // Rtings on HMS II.3
    AutoEqProfile {
        name: "Bose QuietComfort 35 II",
        preamp_db: -1.9,
        nodes: &[
            node(LowShelf, 105.0, -0.9, 0.7),
            node(Peaking, 1703.0, 2.4, 0.33),
            node(Peaking, 2267.0, -4.6, 1.92),
            node(Peaking, 188.0, -1.7, 1.06),
            node(Peaking, 6301.0, -6.4, 6.0),
            node(HighShelf, 10000.0, -1.8, 0.7),
            node(Peaking, 3933.0, -2.0, 6.0),
            node(Peaking, 5005.0, 1.6, 5.99),
            node(Peaking, 1403.0, 0.5, 3.32),
            node(Peaking, 8307.0, 1.3, 5.99),
        ],
    },
    // Rtings on Bruel & Kjaer 5128
    AutoEqProfile {
        name: "Bose QuietComfort Earbuds II",
        preamp_db: -4.2,
        nodes: &[
            node(LowShelf, 105.0, -3.6, 0.7),
            node(Peaking, 4510.0, -4.2, 1.69),
            node(Peaking, 1247.0, 3.0, 1.49),
            node(Peaking, 2336.0, -3.3, 2.57),
            node(Peaking, 455.0, 1.8, 1.33),
            node(HighShelf, 10000.0, 4.2, 0.7),
            node(Peaking, 76.0, 1.4, 0.73),
            node(Peaking, 24.0, -2.0, 2.9),
            node(Peaking, 33.0, -0.9, 2.19),
            node(Peaking, 186.0, -1.0, 4.12),
        ],
    },
    // Filk
    AutoEqProfile {
        name: "Edifier W820NB Plus",
        preamp_db: -3.4,
        nodes: &[
            node(LowShelf, 105.0, -1.1, 0.7),
            node(Peaking, 340.0, 3.5, 1.94),
            node(Peaking, 2914.0, -5.0, 4.3),
            node(Peaking, 7052.0, -3.7, 2.22),
            node(Peaking, 4184.0, 1.9, 2.56),
            node(HighShelf, 10000.0, -2.0, 0.7),
            node(Peaking, 1888.0, 1.4, 3.54),
            node(Peaking, 90.0, 1.1, 3.49),
            node(Peaking, 138.0, -0.7, 2.06),
            node(Peaking, 1218.0, -1.1, 4.47),
        ],
    },
    // Filk
    AutoEqProfile {
        name: "Haylou S35",
        preamp_db: -4.5,
        nodes: &[
            node(LowShelf, 105.0, 3.8, 0.7),
            node(Peaking, 80.0, -9.0, 0.42),
            node(Peaking, 334.0, 5.4, 0.54),
            node(Peaking, 1555.0, -3.4, 0.99),
            node(Peaking, 3235.0, 5.4, 3.27),
            node(HighShelf, 10000.0, -5.1, 0.7),
            node(Peaking, 4665.0, -2.6, 6.0),
            node(Peaking, 5810.0, 2.7, 5.69),
            node(Peaking, 7211.0, -1.4, 5.62),
            node(Peaking, 30.0, -0.5, 3.08),
        ],
    },
    // Rtings on HMS II.3
    AutoEqProfile {
        name: "JBL Tune 510BT",
        preamp_db: -4.6,
        nodes: &[
            node(LowShelf, 105.0, 7.9, 0.7),
            node(Peaking, 53.0, -12.2, 0.69),
            node(Peaking, 1873.0, 3.3, 0.3),
            node(Peaking, 6973.0, -5.3, 2.35),
            node(Peaking, 3979.0, -4.3, 1.79),
            node(HighShelf, 10000.0, -3.7, 0.7),
            node(Peaking, 402.0, -1.2, 0.27),
            node(Peaking, 1875.0, 2.3, 3.7),
            node(Peaking, 429.0, 4.3, 4.17),
            node(Peaking, 153.0, 3.0, 3.92),
        ],
    },
    // Rtings on Bruel & Kjaer 5128
    AutoEqProfile {
        name: "JBL Tune 520BT",
        preamp_db: -6.4,
        nodes: &[
            node(LowShelf, 105.0, 8.0, 0.7),
            node(Peaking, 62.0, -8.3, 0.79),
            node(Peaking, 3532.0, -6.8, 2.66),
            node(Peaking, 2056.0, 2.0, 2.83),
            node(Peaking, 4892.0, 3.8, 0.93),
            node(HighShelf, 10000.0, 3.0, 0.7),
            node(Peaking, 944.0, -1.5, 3.44),
            node(Peaking, 173.0, 0.9, 3.12),
            node(Peaking, 48.0, -1.0, 2.47),
            node(Peaking, 60.0, 1.4, 4.62),
        ],
    },
    // crinacle on 711
    AutoEqProfile {
        name: "KZ EDX Pro",
        preamp_db: -5.1,
        nodes: &[
            node(LowShelf, 105.0, -2.3, 0.7),
            node(Peaking, 169.0, -4.0, 0.82),
            node(Peaking, 9836.0, 2.9, 0.18),
            node(Peaking, 783.0, 3.2, 1.23),
            node(Peaking, 2062.0, -4.8, 2.53),
            node(HighShelf, 10000.0, -6.1, 0.7),
            node(Peaking, 9508.0, 3.3, 2.86),
            node(Peaking, 4965.0, -5.7, 5.27),
            node(Peaking, 3516.0, 2.7, 3.58),
            node(Peaking, 6291.0, 3.2, 5.44),
        ],
    },
    // oratory1990
    AutoEqProfile {
        name: "KZ ZSN Pro X",
        preamp_db: -3.8,
        nodes: &[
            node(LowShelf, 105.0, 0.8, 0.7),
            node(Peaking, 928.0, 5.3, 0.66),
            node(Peaking, 166.0, -3.4, 0.67),
            node(Peaking, 2193.0, -4.4, 0.61),
            node(Peaking, 3392.0, 6.1, 2.82),
            node(HighShelf, 10000.0, -4.4, 0.7),
            node(Peaking, 6459.0, 3.5, 5.25),
            node(Peaking, 4968.0, -3.5, 5.59),
            node(Peaking, 4039.0, 1.3, 6.0),
            node(Peaking, 5964.0, 0.9, 5.91),
        ],
    },
    // Rtings on Bruel & Kjaer 5128
    AutoEqProfile {
        name: "Nothing Ear (a)",
        preamp_db: -6.6,
        nodes: &[
            node(LowShelf, 105.0, 0.5, 0.7),
            node(Peaking, 675.0, 3.8, 0.94),
            node(Peaking, 409.0, -1.4, 0.25),
            node(Peaking, 5658.0, -3.2, 4.24),
            node(Peaking, 48.0, -3.2, 0.56),
            node(HighShelf, 10000.0, 6.6, 0.7),
            node(Peaking, 372.0, -1.4, 3.25),
            node(Peaking, 241.0, 0.8, 2.69),
            node(Peaking, 4414.0, -0.9, 3.0),
            node(Peaking, 509.0, 0.7, 3.63),
        ],
    },
    // Regan Cipher
    AutoEqProfile {
        name: "QCY T13",
        preamp_db: -6.7,
        nodes: &[
            node(LowShelf, 105.0, 2.8, 0.7),
            node(Peaking, 6135.0, 7.0, 1.92),
            node(Peaking, 8749.0, -4.7, 1.73),
            node(Peaking, 4215.0, 5.1, 3.04),
            node(Peaking, 54.0, -9.6, 0.4),
            node(HighShelf, 10000.0, -0.7, 0.7),
            node(Peaking, 685.0, 2.1, 0.93),
            node(Peaking, 255.0, -2.1, 1.04),
            node(Peaking, 152.0, 2.7, 3.46),
            node(Peaking, 2679.0, -1.2, 4.57),
        ],
    },
    // DHRME
    AutoEqProfile {
        name: "QCY MeloBuds Pro",
        preamp_db: -6.5,
        nodes: &[
            node(LowShelf, 105.0, 15.8, 0.7),
            node(Peaking, 45.0, -17.2, 0.31),
            node(Peaking, 223.0, 6.7, 1.28),
            node(Peaking, 543.0, -2.3, 1.95),
            node(Peaking, 828.0, 2.2, 1.15),
            node(HighShelf, 10000.0, 6.5, 0.7),
            node(Peaking, 9004.0, 3.7, 2.34),
            node(Peaking, 5309.0, -2.2, 5.2),
            node(Peaking, 3051.0, -1.6, 3.29),
            node(Peaking, 2057.0, 1.2, 2.86),
        ],
    },
    // Regan Cipher
    AutoEqProfile {
        name: "Redmi Buds 6 Pro",
        preamp_db: -5.8,
        nodes: &[
            node(LowShelf, 105.0, 3.6, 0.7),
            node(Peaking, 931.0, -1.8, 0.18),
            node(Peaking, 6455.0, 5.8, 1.23),
            node(Peaking, 3431.0, 4.5, 3.77),
            node(Peaking, 66.0, -3.0, 0.93),
            node(HighShelf, 10000.0, 4.0, 0.7),
            node(Peaking, 1346.0, 1.9, 2.34),
            node(Peaking, 2262.0, -1.5, 4.25),
            node(Peaking, 893.0, -1.1, 2.94),
            node(Peaking, 304.0, -0.6, 2.32),
        ],
    },
    // oratory1990
    AutoEqProfile {
        name: "Samsung Galaxy Buds",
        preamp_db: -5.6,
        nodes: &[
            node(LowShelf, 105.0, 2.2, 0.7),
            node(Peaking, 173.0, -1.0, 0.18),
            node(Peaking, 4137.0, 2.2, 3.04),
            node(Peaking, 2816.0, -1.8, 2.36),
            node(Peaking, 741.0, 1.5, 1.82),
            node(HighShelf, 10000.0, 5.6, 0.7),
            node(Peaking, 9712.0, -2.5, 5.44),
            node(Peaking, 44.0, -0.5, 2.02),
            node(Peaking, 6476.0, -2.5, 5.88),
            node(Peaking, 7706.0, 1.2, 5.69),
        ],
    },
    // Rtings on HMS II.3
    AutoEqProfile {
        name: "Samsung Galaxy Buds+",
        preamp_db: -2.2,
        nodes: &[
            node(LowShelf, 105.0, -0.6, 0.7),
            node(Peaking, 746.0, 2.4, 1.19),
            node(Peaking, 3565.0, -1.8, 1.5),
            node(Peaking, 1219.0, -2.2, 2.65),
            node(Peaking, 137.0, 0.7, 1.5),
            node(HighShelf, 10000.0, -2.7, 0.7),
            node(Peaking, 8999.0, 1.7, 2.4),
            node(Peaking, 6719.0, -1.9, 5.99),
            node(Peaking, 5634.0, 1.1, 5.71),
            node(Peaking, 37.0, -0.2, 1.97),
        ],
    },
    // Rtings on HMS II.3
    AutoEqProfile {
        name: "Samsung Galaxy Buds Live",
        preamp_db: -5.9,
        nodes: &[
            node(LowShelf, 105.0, 7.0, 0.7),
            node(Peaking, 73.0, -6.3, 0.65),
            node(Peaking, 3538.0, 7.0, 0.51),
            node(Peaking, 7616.0, -6.7, 1.14),
            node(Peaking, 2888.0, -8.9, 2.54),
            node(HighShelf, 10000.0, -1.1, 0.7),
            node(Peaking, 518.0, -1.9, 1.96),
            node(Peaking, 240.0, 1.4, 1.82),
            node(Peaking, 1794.0, 1.3, 3.32),
            node(Peaking, 124.0, -0.6, 2.06),
        ],
    },
    // oratory1990
    AutoEqProfile {
        name: "Samsung Galaxy Buds Pro",
        preamp_db: -2.9,
        nodes: &[
            node(LowShelf, 105.0, 0.4, 0.7),
            node(Peaking, 1366.0, 2.8, 0.97),
            node(Peaking, 171.0, -2.9, 0.65),
            node(Peaking, 783.0, 1.1, 2.15),
            node(Peaking, 3330.0, 0.8, 3.58),
            node(HighShelf, 10000.0, -5.5, 0.7),
            node(Peaking, 10000.0, -0.1, 4.71),
            node(Peaking, 8082.0, -0.6, 3.41),
            node(Peaking, 5048.0, -0.5, 5.12),
            node(Peaking, 38.0, -0.1, 2.07),
        ],
    },
    // oratory1990
    AutoEqProfile {
        name: "Samsung Galaxy Buds2",
        preamp_db: -4.6,
        nodes: &[
            node(LowShelf, 105.0, 1.7, 0.7),
            node(Peaking, 4739.0, 4.8, 1.27),
            node(Peaking, 88.0, -1.9, 0.26),
            node(Peaking, 6935.0, -3.8, 4.18),
            node(Peaking, 827.0, 0.9, 2.57),
            node(HighShelf, 10000.0, 3.1, 0.7),
            node(Peaking, 1484.0, -1.0, 2.64),
            node(Peaking, 7930.0, -1.3, 5.82),
            node(Peaking, 1026.0, 0.5, 4.03),
            node(Peaking, 41.0, -0.2, 1.94),
        ],
    },
    // Rtings on Bruel & Kjaer 5128
    AutoEqProfile {
        name: "Samsung Galaxy Buds3",
        preamp_db: -4.3,
        nodes: &[
            node(LowShelf, 105.0, 3.8, 0.7),
            node(Peaking, 5450.0, 3.2, 1.89),
            node(Peaking, 1685.0, -4.7, 2.9),
            node(Peaking, 66.0, -3.1, 0.53),
            node(Peaking, 3405.0, 2.4, 1.78),
            node(HighShelf, 10000.0, 4.3, 0.7),
            node(Peaking, 635.0, -0.8, 1.49),
            node(Peaking, 1126.0, 1.3, 3.08),
            node(Peaking, 6820.0, -1.7, 5.98),
            node(Peaking, 1441.0, -0.8, 6.0),
        ],
    },
    // Rtings on Bruel & Kjaer 5128
    AutoEqProfile {
        name: "Sennheiser HD 25",
        preamp_db: -6.5,
        nodes: &[
            node(LowShelf, 105.0, 6.7, 0.7),
            node(Peaking, 235.0, -4.9, 0.39),
            node(Peaking, 597.0, 5.8, 1.0),
            node(Peaking, 5303.0, 7.3, 1.74),
            node(Peaking, 8484.0, -6.0, 1.2),
            node(HighShelf, 10000.0, 4.5, 0.7),
            node(Peaking, 56.0, 0.8, 2.17),
            node(Peaking, 91.0, -1.1, 2.6),
            node(Peaking, 176.0, 0.8, 2.47),
            node(Peaking, 279.0, -0.6, 2.16),
        ],
    },
    // oratory1990
    AutoEqProfile {
        name: "Sony WF-1000XM4",
        preamp_db: -7.5,
        nodes: &[
            node(LowShelf, 105.0, -0.6, 0.7),
            node(Peaking, 176.0, -4.2, 0.6),
            node(Peaking, 9973.0, 3.7, 1.01),
            node(Peaking, 6316.0, 4.4, 0.91),
            node(Peaking, 498.0, -1.4, 1.46),
            node(HighShelf, 10000.0, 3.7, 0.7),
            node(Peaking, 1732.0, 1.2, 2.28),
            node(Peaking, 3942.0, -0.8, 3.1),
            node(Peaking, 978.0, -0.3, 1.49),
            node(Peaking, 38.0, -0.2, 2.02),
        ],
    },
    // oratory1990
    AutoEqProfile {
        name: "Sony WF-1000XM3",
        preamp_db: -3.9,
        nodes: &[
            node(LowShelf, 105.0, 4.2, 0.7),
            node(Peaking, 121.0, -3.6, 0.55),
            node(Peaking, 4159.0, 2.2, 2.21),
            node(Peaking, 7193.0, 2.5, 3.75),
            node(Peaking, 925.0, 1.4, 2.39),
            node(HighShelf, 10000.0, -4.6, 0.7),
            node(Peaking, 8983.0, 2.0, 2.67),
            node(Peaking, 1941.0, 1.2, 2.99),
            node(Peaking, 2602.0, -0.8, 4.48),
            node(Peaking, 991.0, -0.3, 3.35),
        ],
    },
    // oratory1990
    AutoEqProfile {
        name: "Sony WH-1000XM3",
        preamp_db: -5.3,
        nodes: &[
            node(LowShelf, 105.0, -4.1, 0.7),
            node(Peaking, 143.0, -5.9, 1.02),
            node(Peaking, 1411.0, 6.2, 1.1),
            node(Peaking, 697.0, -2.8, 0.92),
            node(Peaking, 4315.0, 4.4, 1.98),
            node(HighShelf, 10000.0, 1.4, 0.7),
            node(Peaking, 9032.0, -1.5, 2.0),
            node(Peaking, 6657.0, 2.1, 6.0),
            node(Peaking, 5637.0, -1.2, 5.83),
            node(Peaking, 55.0, 0.3, 2.24),
        ],
    },
    // oratory1990
    AutoEqProfile {
        name: "Sony WH-CH510",
        preamp_db: -6.4,
        nodes: &[
            node(LowShelf, 105.0, 5.5, 0.7),
            node(Peaking, 68.0, -9.8, 0.83),
            node(Peaking, 5368.0, 6.4, 2.11),
            node(Peaking, 1401.0, -2.1, 2.2),
            node(Peaking, 2257.0, 0.9, 2.59),
            node(HighShelf, 10000.0, -0.7, 0.7),
            node(Peaking, 239.0, 1.2, 1.05),
            node(Peaking, 120.0, -1.1, 1.75),
            node(Peaking, 576.0, -0.7, 2.91),
            node(Peaking, 68.0, 0.4, 2.76),
        ],
    },
    // Rtings on HMS II.3
    AutoEqProfile {
        name: "Sony WH-CH520",
        preamp_db: -6.7,
        nodes: &[
            node(LowShelf, 105.0, 5.4, 0.7),
            node(Peaking, 5060.0, 7.1, 2.23),
            node(Peaking, 64.0, -6.4, 0.83),
            node(Peaking, 3013.0, -3.9, 3.47),
            node(Peaking, 871.0, -0.8, 1.82),
            node(HighShelf, 10000.0, -3.2, 0.7),
            node(Peaking, 9568.0, -1.7, 1.47),
            node(Peaking, 6627.0, 2.9, 5.95),
            node(Peaking, 1837.0, 1.5, 4.58),
            node(Peaking, 386.0, 0.7, 4.78),
        ],
    },
    // Rtings on Bruel & Kjaer 5128
    AutoEqProfile {
        name: "Sony WH-CH720N",
        preamp_db: -8.6,
        nodes: &[
            node(LowShelf, 105.0, -1.4, 0.7),
            node(Peaking, 152.0, -5.9, 1.16),
            node(Peaking, 1296.0, 6.6, 1.16),
            node(Peaking, 4381.0, 8.8, 1.34),
            node(Peaking, 8912.0, -5.6, 0.18),
            node(HighShelf, 10000.0, 10.5, 0.7),
            node(Peaking, 419.0, 3.1, 2.95),
            node(Peaking, 10000.0, -5.1, 1.66),
            node(Peaking, 299.0, -1.5, 1.98),
            node(Peaking, 504.0, 0.2, 2.46),
        ],
    },
];

/// The order the user sees: "Ninguno" first, then by name. (The table keeps its own order: the
/// chosen profile is saved by its position there.)
pub fn display_order() -> Vec<usize> {
    let mut order: Vec<usize> = (1..AUTOEQ_PROFILES.len()).collect();
    order.sort_by_key(|&i| AUTOEQ_PROFILES[i].name.to_lowercase());
    order.insert(0, 0);
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_choices_keep_their_profile_and_names_are_unique() {
        // Positions saved by older versions.
        assert_eq!(AUTOEQ_PROFILES[1].name, "Apple AirPods Pro (2ª gen)");
        assert_eq!(AUTOEQ_PROFILES[29].name, "HyperX Cloud II");
        let mut names: Vec<_> = AUTOEQ_PROFILES.iter().map(|p| p.name.to_lowercase()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), AUTOEQ_PROFILES.len());
        let order = display_order();
        assert_eq!((order[0], order.len()), (0, AUTOEQ_PROFILES.len()));
    }
}
