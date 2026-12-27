//! Commands that can be called both with a prefix and as a slash command.

use std::sync::Arc;

use super::core::WeakCommand;
use super::errors::CommandError;
use super::Context;
use crate::abc::Snowflake;
use crate::app_commands::{self, AppCommandError, OptionValue};
use crate::errors::{Error, Result};
use crate::{Interaction, events};

/// The command error inside an application command error, or a `HybridCommandError` around it.
pub(crate) fn hybrid_error(error: AppCommandError) -> CommandError {
    if let Some(Error::CommandError(inner)) = error.original() {
        return (**inner).clone();
    }
    CommandError::HybridCommandError { original: Arc::new(error) }
}

/// Runs the hybrid command behind a slash command.
pub(crate) async fn invoke(
    command: &WeakCommand,
    app_command: &app_commands::Command,
    interaction: &Interaction,
) -> Result<(), AppCommandError> {
    let failed = |error| AppCommandError::from_invoke(&app_command.into(), error);
    let command = command.upgrade().ok_or_else(|| failed(Error::msg("the hybrid command no longer exists")))?;
    let ctx = Context::from_interaction(interaction).await.map_err(failed)?;
    let state = &ctx.bot.state;
    state.dispatch::<events::Command>(ctx.clone());
    let result = match command.invoke_interaction(&ctx, app_command).await {
        Ok(()) => {
            if !ctx.command_failed() {
                state.dispatch::<events::CommandCompletion>(ctx.clone());
            }
            Ok(())
        }
        Err(Error::AppCommandError(error))
            if matches!(*error, AppCommandError::CommandSignatureMismatch { .. }) =>
        {
            return Err(*error);
        }
        Err(Error::AppCommandError(error)) => command.dispatch_error(&ctx, hybrid_error(*error)).await,
        Err(Error::CommandError(error)) => command.dispatch_error(&ctx, *error).await,
        Err(error) => Err(error),
    };
    if ctx.command_failed() {
        interaction.set_command_failed();
    }
    result.map_err(failed)
}

/// The value of an option as the text of a flag, which the converter of the flag reads again.
///
/// shortcut: a member or channel that is not cached is looked up once more, pass the value itself
/// if that ever costs too much.
pub(crate) fn flag_texts(value: &OptionValue) -> Result<Vec<String>> {
    let text = match value {
        OptionValue::User(user) => user.id().to_string(),
        OptionValue::Channel(channel) => channel.id().to_string(),
        OptionValue::Thread(thread) => thread.id().to_string(),
        OptionValue::Role(role) => role.id().to_string(),
        OptionValue::Attachment(_) => {
            return Err(Error::type_("discord.Attachment is not supported in flags"));
        }
        other => other.to_string(),
    };
    Ok(vec![text])
}
