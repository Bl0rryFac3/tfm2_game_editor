//! Resolve matching native uploads from the current save. Ordinary portraits
//! are original approximations driven by the six appearance numbers.
use super::*;

const INK_PIXEL: &str = "#0a1120ff";
const SKIN: &str = "#ffd7b3ff";
const SHADE: &str = "#e8a17bff";

// Hair and clothing use different palettes. These authored colors approximate
// the observed in-game portraits. Unobserved swatches remain estimates.
const HAIR: [&str; 16] = [
    "#393145ff", "#f2f5ebff", "#805e42ff", "#c1bee1ff",
    "#e4ca8cff", "#61decaff", "#895c7dff", "#dcaf90ff",
    "#737cbfff", "#50ababff", "#763be0ff", "#74283aff",
    "#e3df87ff", "#dd9470ff", "#838da8ff", "#96d5e1ff",
];
const CLOTH: [&str; 16] = [
    "#42434fff", "#f1f3eeff", "#729afaff", "#fac2b6ff",
    "#36cfb0ff", "#1595daff", "#fee36cff", "#dcaf90ff",
    "#2024acff", "#9b84deff", "#5322a0ff", "#a2dc30ff",
    "#25a18fff", "#188037ff", "#e88db8ff", "#f13d18ff",
];

fn tint(palette: &[&'static str; 16], index: u8) -> &'static str {
    palette.get(index as usize).copied().unwrap_or("#778699ff")
}

fn glasses_tint(glasses: u8) -> &'static str {
    match glasses {
        2 => "#a45648ff",
        3 => "#d59b36ff",
        4 => "#405d88ff",
        5 => "#bc414bff",
        6 => "#4957a2ff",
        _ => "#171a28ff",
    }
}

impl Ui {
    // This small rendering stays bounded even with a full twelve-player list.
    // Missing/custom art falls back to the athlete's real position.
    fn custom_face(&mut self,id:usize,x:i32,y:i32,size:i32){
        // Numeric IDs only. Never interpolate a save-supplied asset or path.
        // The host's logo resolver handles custom: entries from this save.
        self.art(x, y, size, &format!("custom:custom_athlete_face/{id}"), true);
    }
    pub(super) fn mini(&mut self, d: &Snapshot, m: &Member, x: i32, y: i32) {
        if d.portraits.contains(&m.id){self.custom_face(m.id,x,y,29);return;}
        let face = if m.id == d.id {
            d.avatar
        } else {
            d.teammate_badges
                .iter()
                .find(|row| row.0 == m.id)
                .map(|row| row.1)
        };
        let Some([hair, color, glasses, shirt, pants, _]) = face else {
            if let Some(pos) = m.primary() {
                self.image(x + 3, y + 5, 22, 22, POSITIONS[pos]);
            }
            return;
        };
        self.block(x + 2, y, 24, 22, INK_PIXEL, 6);
        self.block(x + 4, y + 2, 20, 17, SKIN, 4);
        if hair != 0 {
            self.block(x + 3, y + 1, 22, 6, tint(&HAIR, color), 3);
            self.block(
                x + 3,
                y + 4,
                4,
                if hair % 3 == 1 { 10 } else { 6 },
                tint(&HAIR, color),
                1,
            );
        }
        if glasses != 0 {
            self.block(x + 9, y + 9, 16, 5, INK_PIXEL, 1);
        }
        for i in [10, 19] {
            self.block(
                x + i,
                y + 10,
                3,
                3,
                if glasses == 0 { INK_PIXEL } else { "#a6c1daff" },
                0,
            );
        }
        self.block(x + 4, y + 19, 20, 12, INK_PIXEL, 3);
        self.block(x + 5, y + 20, 18, 6, tint(&CLOTH, shirt), 2);
        self.block(x + 7, y + 26, 14, 3, tint(&CLOTH, pants), 1);
    }

    pub(super) fn portrait(&mut self, d: &Snapshot, p: &Member) {
        self.frame(280, 101, 120, 120, "#4d837eff", "#182e3bff", 13);
        self.block(296, 206, 88, 8, "#10212aff", 4);
        if d.portraits.contains(&p.id){self.custom_face(p.id,284,105,112);return;}
        let Some([hair, color, glasses, top, pants, chain]) = d.avatar else {
            self.mid(
                280,
                100,
                120,
                120,
                41,
                MINT,
                p.name.chars().take(2).collect::<String>(),
            );
            return;
        };
        // Build rows in palette indices. Coalesce adjoining cells of the
        // same colour and scale endpoints together to avoid hairline cracks.
        let mut rows = [
            *b"     KKKKKKK      ",
            *b"   KKHHHHHHHKK    ",
            *b"  KHHHLLLHHHHHK   ",
            *b"  KHHHHHHHHHHHHK  ",
            *b"  KHHHHSSSSSSHHK  ",
            *b"  KHHSSSSSSSSSHK  ",
            *b"  KHMSSGGGSGGGSK  ",
            *b"  KSMSSGEGGGEGSK  ",
            *b"  KSMSSSSSSSSSSK  ",
            *b"   KHMMSSSWSSMK   ",
            *b"    KKKMMMMMKK    ",
            *b"   KTTTKSSKTTTK   ",
            *b"  KTTTTTNNNTTTTK  ",
            *b"  KTTTTTTNTTTTTK  ",
            *b"  KSSKTTTTTTKSSK  ",
            *b"   KKKPPPKPPKKK   ",
            *b"     KPPPKPPK     ",
            *b"    KKKKKKKKKK    ",
        ];
        if hair != 0 {
            match hair % 3 {
                0 => {
                    rows[4] = *b"  KHHHSSSSSHHHHK  ";
                    rows[5] = *b"  KHHSSSSSSSSHHK  ";
                }
                1 => {
                    rows[3] = *b"  KHHHHHHSSSSHHK  ";
                    rows[4] = *b"  KHHHSSSSSSSSHK  ";
                }
                _ => {
                    rows[0] = *b"    KK KK KKK     ";
                    rows[1] = *b"   KHHKHHKHHHKK   ";
                    rows[4] = *b"  KHHHHSSHHSSHHK  ";
                }
            }
        }
        for (row, cells) in rows.iter().enumerate() {
            let pixel = |ch: u8| match ch {
                b'K' => INK_PIXEL,
                b'S' => SKIN,
                b'M' => SHADE,
                b'H' | b'L' if hair == 0 => SKIN,
                b'L' => match color {
                    0 => "#705e74ff",
                    1 | 3 => "#f0efffff",
                    4 | 12 => "#fff2b1ff",
                    11 => "#b9576dff",
                    2 | 8 | 10 => "#bfa7ffff",
                    5 | 9 | 15 => "#b1eff8ff",
                    _ => "#ffe0a8ff",
                },
                b'H' => tint(&HAIR, color),
                b'G' if glasses == 0 => SKIN,
                b'G' => glasses_tint(glasses),
                b'E' if glasses == 0 => INK_PIXEL,
                b'E' => "#78859eff",
                b'W' => "#b16e59ff",
                b'T' => tint(&CLOTH, top),
                b'P' => tint(&CLOTH, pants),
                b'N' if chain != 0 => "#f7d376ff",
                b'N' => tint(&CLOTH, top),
                _ => "",
            };
            let mut start = 0;
            while start < cells.len() {
                let c = pixel(cells[start]);
                let mut end = start + 1;
                while end < cells.len() && pixel(cells[end]) == c {
                    end += 1;
                }
                if !c.is_empty() {
                    self.block(
                        286 + 6 * start as i32,
                        105 + 6 * row as i32,
                        6 * (end - start) as i32,
                        6,
                        c,
                        0,
                    );
                }
                start = end;
            }
        }
    }
}
