use serenity::all::{
    CommandInteraction, CommandOptionType, Context, CreateCommand, CreateCommandOption,
};

use crate::utils::anilist::run_search;

pub fn register() -> CreateCommand {
    CreateCommand::new("manga")
        .description("📚 🎌 Search for manga information")
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "title",
                "The title of the manga you want to search for",
            )
            .required(true),
        )
}

pub async fn run(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    run_search(ctx, interaction, "MANGA").await;
    Ok(())
}
