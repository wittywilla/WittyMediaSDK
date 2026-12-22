//! `witty-mock-server [address] [film.mp4]`: runs the made-up server until it's stopped.

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let address = args.next().unwrap_or_else(|| "127.0.0.1:9899".into());
    if address.ends_with(":9797") {
        return Err("Port 9797 is for real servers. Choose another.".into());
    }
    let film =
        args.next().map(std::fs::read).transpose().map_err(|error| format!("The film can't be read: {error}"))?;
    let mock = witty_mock_server::Mock::start(&address, film)?;
    println!("{} (sign in as {} with {})", mock.url(), witty_mock_server::NAME, witty_mock_server::PASSWORD);
    // What a device that already trusts this server keeps as its trusted.json.
    println!("trusted: {}", mock.trusted_file().replace('\n', " "));
    let mut told = 0;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        for request in &mock.seen()[told..] {
            println!("{request}");
            told += 1;
        }
    }
}
