use std::env;

use serenity::all::{ApplicationId, Command, GuildId, Http};

use mia_is_bot::commands::all_commands;

const SUCCESS_ASCII: &str = r#"
  ███████╗ ██╗   ██╗  ██████╗   ██████╗  ███████╗ ███████╗ ███████╗
  ██╔════╝ ██║   ██║ ██╔════╝  ██╔════╝  ██╔════╝ ██╔════╝ ██╔════╝
  ███████╗ ██║   ██║ ██║       ██║       █████╗   ███████╗ ███████╗
  ╚════██║ ██║   ██║ ██║       ██║       ██╔══╝   ╚════██║ ╚════██║
  ███████║ ╚██████╔╝ ╚██████╗  ╚██████╗  ███████╗ ███████║ ███████║
  ╚══════╝  ╚═════╝   ╚═════╝   ╚═════╝  ╚══════╝ ╚══════╝ ╚══════╝
"#;

#[tokio::main]
async fn main() {
    let _ = dotenvy::dotenv();

    if let Err(err) = deploy().await {
        eprintln!("❌ Failed to deploy commands: {err:?}");
        std::process::exit(1);
    }
}

async fn deploy() -> anyhow::Result<()> {
    let token = env::var("TOKEN").map_err(|_| anyhow::anyhow!("TOKEN is not set in .env"))?;
    let client_id_str =
        env::var("CLIENT_ID").map_err(|_| anyhow::anyhow!("CLIENT_ID is not set in .env"))?;
    let client_id: u64 = client_id_str
        .trim()
        .parse()
        .map_err(|_| anyhow::anyhow!("CLIENT_ID must be a valid Discord snowflake integer"))?;

    let commands = all_commands();
    println!("\n🚀 Registering {} slash commands...\n", commands.len());

    let http = Http::new(&token);
    http.set_application_id(ApplicationId::new(client_id));

    let guild_id_env = env::var("GUILD_ID").ok().filter(|s| !s.trim().is_empty());

    if let Some(guild_id_str) = guild_id_env {
        let guild_id_u64: u64 = guild_id_str
            .trim()
            .parse()
            .map_err(|_| anyhow::anyhow!("GUILD_ID must be a valid Discord snowflake integer"))?;
        let guild_id = GuildId::new(guild_id_u64);
        let deployed = guild_id.set_commands(&http, commands).await?;
        println!("{SUCCESS_ASCII}");
        println!(
            "✅ Successfully deployed {} guild commands!",
            deployed.len()
        );
    } else {
        let deployed = Command::set_global_commands(&http, commands).await?;
        println!("{SUCCESS_ASCII}");
        println!(
            "✅ Successfully deployed {} global commands!",
            deployed.len()
        );
    }

    Ok(())
}
