//! Deterministic inputs shared by two independent writers. No expected bytes here.
pub const COUNT: u32 = 4096;
pub const TABLE: [u8; 5] = [232, 128, 43, 9, 0];
#[derive(Clone, Copy, Debug)]
pub enum Op {
    Interval(u32, u32, u32),
    Binary(u32, u32, u32),
    Bit(bool, u32),
    Symbol(usize),
    Uint(u32, u32),
    Raw(u32, u32),
    Laplace(i32, u32, u32),
    Patch(u8, u32),
    Shrink(usize),
}
pub fn script(id: u32) -> Vec<Op> {
    use Op::*;
    let mut s = id + 1;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s
    };
    let mut v = vec![];
    let k = id % 8 + 1;
    if !id.is_multiple_of(3) {
        v.push(Binary(0, 1, k));
    }
    let n = id % 96;
    for i in 0..n {
        if !id.is_multiple_of(3) && i == id % 5 {
            v.push(Patch((next() % (1 << k)) as u8, k));
        }
        let a = next();
        let b = next();
        let p = b % 15 + 1;
        v.push(match next() % 9 {
            0 => {
                let count = b % 32767 + 2;
                let lo = a % count;
                Interval(lo, lo + 1 + next() % (count - lo), count)
            }
            1 => {
                let lo = a % (1 << p);
                Binary(lo, lo + 1, p)
            }
            2 => Bit(a & 1 == 1, p),
            3 => Symbol((a % 5) as usize),
            4 => {
                let count = b.max(2);
                Uint(a % count, count)
            }
            5 => {
                let bits = 1 + b % 25;
                Raw(a % (1 << bits), bits)
            }
            6 => Laplace(
                (a % 129) as i32 - 64,
                1024 + b % 24000,
                4096 + next() % 7000,
            ),
            7 => {
                let count = [2, 255, 256, 257, 1024, 65535][b as usize % 6];
                Uint(a % count, count)
            }
            _ => Bit(false, 1),
        });
    }
    if id.is_multiple_of(2) {
        v.push(Shrink(384));
    }
    v
}
