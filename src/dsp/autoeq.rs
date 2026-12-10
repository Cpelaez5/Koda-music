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
];
