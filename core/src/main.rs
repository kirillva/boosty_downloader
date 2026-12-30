use anyhow::Result;
use boosty_downloader_core::cli_args::{ParseOutcome, parse_args};
use boosty_downloader_core::non_interactive::{
    PlainLogger, run_download, run_list_tags, run_make_book,
};
use boosty_downloader_core::{
    ConsoleLogger, handle_menu, init_client, make_client, print_error, print_help,
    set_config_path_override, set_logger,
};

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let outcome = match parse_args(&args) {
        Ok(outcome) => outcome,
        Err(message) => {
            eprintln!("error: {message}");
            std::process::exit(2);
        }
    };

    match outcome {
        ParseOutcome::Help => {
            print_help();
        }
        ParseOutcome::Interactive { config } => {
            if let Some(path) = config {
                set_config_path_override(Some(path));
            }
            set_logger(ConsoleLogger);
            if let Err(e) = run_interactive().await {
                print_error(&e);
                std::process::exit(1);
            }
        }
        ParseOutcome::Download(args) => {
            set_logger(PlainLogger);
            let code = run_download(args).await;
            std::process::exit(code);
        }
        ParseOutcome::ListTags(args) => {
            set_logger(PlainLogger);
            let code = run_list_tags(args).await;
            std::process::exit(code);
        }
        ParseOutcome::MakeBook(args) => {
            set_logger(PlainLogger);
            let code = run_make_book(args).await;
            std::process::exit(code);
        }
    }
}

async fn run_interactive() -> Result<()> {
    let client = make_client().await?;
    init_client(&client).await?;

    loop {
        if !handle_menu(&client).await? {
            break;
        }
    }

    Ok(())
}
