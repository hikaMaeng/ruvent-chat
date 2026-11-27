use super::*;
use tokio::io::BufReader;

async fn lines(input: &[u8], limit: usize, capacity: usize) -> Vec<Result<String, String>> {
    let mut reader = BufReader::with_capacity(capacity, input);
    let mut buf = Vec::new();
    let mut out = Vec::new();
    loop {
        match read_line(&mut reader, &mut buf, limit).await {
            Ok(true) => out.push(Ok(String::from_utf8(buf.clone()).unwrap())),
            Ok(false) => return out,
            Err(error) => {
                out.push(Err(error.to_string()));
                return out;
            }
        }
    }
}

#[tokio::test]
async fn lines_split_on_newline_and_drop_a_carriage_return() {
    let got = lines(b"a\nbb\r\nccc\n", 16, 2).await;
    assert_eq!(got, vec![Ok("a".into()), Ok("bb".into()), Ok("ccc".into())]);
}

#[tokio::test]
async fn an_unfinished_last_line_is_dropped() {
    assert_eq!(lines(b"a\npartial", 16, 4).await, vec![Ok("a".into())]);
}

#[tokio::test]
async fn a_line_at_the_limit_passes_and_one_past_it_fails_even_across_buffer_refills() {
    assert_eq!(lines(b"12345\n", 5, 2).await, vec![Ok("12345".into())]);
    let got = lines(b"123456\nnext\n", 5, 2).await;
    assert_eq!(got, vec![Err("a line longer than 5 bytes".into())]);
}

#[test]
fn decode_accepts_a_line_with_or_without_its_newline() {
    let a: serde_json::Value = decode(b"{\"x\":1}\r\n").unwrap();
    let b: serde_json::Value = decode(b"{\"x\":1}").unwrap();
    assert_eq!(a, b);
}
