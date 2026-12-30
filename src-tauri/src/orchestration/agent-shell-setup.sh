# Written by Forge. Its agents' shells run this after your startup files, so `forge` is the CLI of the app that
# started them. It changes nothing outside those shells.
forge_operator_env=${FORGE_OPERATOR_CLAUDE_ENV_FILE-}
unset FORGE_OPERATOR_CLAUDE_ENV_FILE
[ ! -r "$forge_operator_env" ] || . "$forge_operator_env"
unset forge_operator_env
unalias forge 2>/dev/null || :
unset -f forge 2>/dev/null || :
export PATH=@FORGE_CLI_DIRECTORY@:"$PATH"
