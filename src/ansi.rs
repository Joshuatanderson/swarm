/// Strip ANSI escape sequences from raw terminal output.
///
/// Handles:
/// - CSI sequences: ESC [ ... final_byte
/// - OSC sequences: ESC ] ... ST (where ST = ESC \ or BEL)
/// - Simple two-byte escapes: ESC + single char
pub fn strip(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] == 0x1b {
            i += 1;
            if i >= input.len() {
                break;
            }
            match input[i] {
                b'[' => {
                    // CSI sequence: consume until 0x40..=0x7E
                    i += 1;
                    while i < input.len() && !(0x40..=0x7E).contains(&input[i]) {
                        i += 1;
                    }
                    if i < input.len() {
                        i += 1; // skip final byte
                    }
                }
                b']' => {
                    // OSC sequence: consume until BEL (0x07) or ST (ESC \)
                    i += 1;
                    while i < input.len() {
                        if input[i] == 0x07 {
                            i += 1;
                            break;
                        }
                        if input[i] == 0x1b && i + 1 < input.len() && input[i + 1] == b'\\' {
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                }
                _ => {
                    // Two-byte escape (e.g., ESC M, ESC 7, ESC 8).
                    i += 1;
                }
            }
        } else {
            out.push(input[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_sgr_color_codes() {
        let input = b"\x1b[31mhello\x1b[0m world";
        assert_eq!(strip(input), b"hello world");
    }

    #[test]
    fn strips_cursor_movement() {
        // CSI 5A = cursor up 5
        let input = b"before\x1b[5Aafter";
        assert_eq!(strip(input), b"beforeafter");
    }

    #[test]
    fn strips_osc_title_sequence() {
        // OSC 0;title BEL
        let input = b"\x1b]0;My Title\x07visible";
        assert_eq!(strip(input), b"visible");
    }

    #[test]
    fn strips_osc_with_st_terminator() {
        // OSC terminated by ESC backslash
        let input = b"\x1b]0;title\x1b\\visible";
        assert_eq!(strip(input), b"visible");
    }

    #[test]
    fn passthrough_plain_text() {
        let input = b"just plain text\n";
        assert_eq!(strip(input), input.to_vec());
    }

    #[test]
    fn strips_two_byte_escape() {
        // ESC M = reverse index
        let input = b"a\x1bMb";
        assert_eq!(strip(input), b"ab");
    }
}
