//! Intentionally messy fixture for the `llm-loop` scenario — do NOT copy into production code.
pub fn oversized_report(rows: &[u32]) -> Vec<String> {
    let mut out = Vec::new();
    for (idx, value) in rows.iter().enumerate() {
        let position = idx + 1;
        let doubled = value * 2;
        let tripled = value * 3;
        let squared = value * value;
        let bucket = if *value % 3 == 0 {
            "fizz"
        } else if *value % 5 == 0 {
            "buzz"
        } else {
            "plain"
        };
        let parity = if value % 2 == 0 { "even" } else { "odd" };
        let sign = if *value == 0 {
            "zero"
        } else if *value < 10 {
            "small"
        } else {
            "large"
        };
        let magnitude = value.to_string().len();
        let label = format!("row-{position}-{bucket}-{parity}");
        out.push(format!("{label}={value}"));
        out.push(format!("double-{position}={doubled}"));
        out.push(format!("triple-{position}={tripled}"));
        out.push(format!("square-{position}={squared}"));
        out.push(format!("sign-{position}={sign}"));
        out.push(format!("width-{position}={magnitude}"));
        let tag_a = format!("a:{value}");
        let tag_b = format!("b:{doubled}");
        let tag_c = format!("c:{tripled}");
        let tag_d = format!("d:{squared}");
        let tag_e = format!("e:{position}");
        let tag_f = format!("f:{magnitude}");
        let tag_g = format!("g:{bucket}");
        let tag_h = format!("h:{parity}");
        out.push(tag_a);
        out.push(tag_b);
        out.push(tag_c);
        out.push(tag_d);
        out.push(tag_e);
        out.push(tag_f);
        out.push(tag_g);
        out.push(tag_h);
        let checksum = value
            .wrapping_add(position as u32)
            .wrapping_add(doubled)
            .wrapping_add(tripled)
            .wrapping_add(squared);
        out.push(format!("sum-{position}={checksum}"));
        let doubled_again = checksum.wrapping_mul(2);
        let tripled_again = checksum.wrapping_mul(3);
        let mixed = doubled_again ^ tripled_again;
        out.push(format!("mix-{position}={mixed}"));
        let mask = if *value > 100 { 0xff } else { 0x0f };
        let masked = checksum & mask;
        let inverted = !masked;
        out.push(format!("mask-{position}={masked}"));
        out.push(format!("inv-{position}={inverted}"));
        let fallback = if *value % 2 == 0 {
            "choose-even"
        } else {
            "choose-odd"
        };
        out.push(format!("choice-{position}={fallback}"));
        let low_byte = (checksum & 0xff) as u8;
        let high_byte = ((checksum >> 8) & 0xff) as u8;
        let folded = low_byte ^ high_byte;
        out.push(format!("low-{position}={low_byte}"));
        out.push(format!("high-{position}={high_byte}"));
        out.push(format!("fold-{position}={folded}"));
        let is_big = *value > 1_000;
        let is_tiny = *value < 5;
        let size_class = if is_big {
            "bulk"
        } else if is_tiny {
            "micro"
        } else {
            "standard"
        };
        out.push(format!("class-{position}={size_class}"));
        let mut digits = *value;
        let mut count = 0u32;
        loop {
            digits /= 10;
            count += 1;
            if digits == 0 {
                break;
            }
        }
        out.push(format!("digits-{position}={count}"));
        let rotated = value.rotate_left(3);
        let swapped = value.swap_bytes();
        let next = value.wrapping_add(1);
        out.push(format!("rot-{position}={rotated}"));
        out.push(format!("swap-{position}={swapped}"));
        out.push(format!("next-{position}={next}"));
        let step_01 = next.wrapping_add(1);
        let step_02 = step_01.wrapping_add(1);
        let step_03 = step_02.wrapping_add(1);
        let step_04 = step_03.wrapping_add(1);
        let step_05 = step_04.wrapping_add(1);
        out.push(format!("step01-{position}={step_01}"));
        out.push(format!("step02-{position}={step_02}"));
        out.push(format!("step03-{position}={step_03}"));
        out.push(format!("step04-{position}={step_04}"));
        out.push(format!("step05-{position}={step_05}"));
        let step_06 = step_05.wrapping_add(1);
        let step_07 = step_06.wrapping_add(1);
        let step_08 = step_07.wrapping_add(1);
        let step_09 = step_08.wrapping_add(1);
        let step_10 = step_09.wrapping_add(1);
        out.push(format!("step06-{position}={step_06}"));
        out.push(format!("step07-{position}={step_07}"));
        out.push(format!("step08-{position}={step_08}"));
        out.push(format!("step09-{position}={step_09}"));
        out.push(format!("step10-{position}={step_10}"));
        let step_11 = step_10.wrapping_add(1);
        let step_12 = step_11.wrapping_add(1);
        let step_13 = step_12.wrapping_add(1);
        let step_14 = step_13.wrapping_add(1);
        let step_15 = step_14.wrapping_add(1);
        out.push(format!("step11-{position}={step_11}"));
        out.push(format!("step12-{position}={step_12}"));
        out.push(format!("step13-{position}={step_13}"));
        out.push(format!("step14-{position}={step_14}"));
        out.push(format!("step15-{position}={step_15}"));
        let extra_tag = format!("extra:{step_15}:{size_class}");
        let extra_trim = extra_tag.trim().to_string();
        out.push(extra_trim);
    }
    let tail_count = out.len();
    out.push(format!("tail-count={tail_count}"));
    out.push(format!("input-rows={}", rows.len()));
    out
}

fn unused_cache_key(id: u32) -> u32 {
    id.wrapping_mul(31)
}
