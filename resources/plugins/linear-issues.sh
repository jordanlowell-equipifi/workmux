#!/bin/sh
# Linear issues assigned to you, as a workmux dashboard plugin tab.
#
# Prints the JSON that workmux reads from a plugin's stdout: one row per open
# issue, its description as the preview, and Enter running `workmux add` with
# the branch name Linear suggests for the issue.
#
# Setup:
#   1. Create a personal API key in Linear (Settings > Security & access).
#   2. Give the script the key one of three ways, checked in this order:
#        - Export LINEAR_API_KEY.
#        - Export LINEAR_API_KEY as an op:// reference (e.g.
#          "op://Private/Linear/credential"); the 1Password CLI resolves it.
#        - Write the raw key to ~/.config/workmux/linear-api-key.
#      A dashboard opened in a tmux popup gets the tmux server's environment,
#      not your shell's.
#   3. Copy this script, make it executable, and add it to
#      ~/.config/workmux/config.yaml:
#
#        dashboard:
#          plugins:
#            - name: Linear
#              command: ~/.config/workmux/plugins/linear-issues.sh
#
# Requires curl and jq. Requires the op CLI, signed in, only if you use an
# op:// reference.
set -eu

key_file=${LINEAR_API_KEY_FILE:-$HOME/.config/workmux/linear-api-key}
key=${LINEAR_API_KEY:-$(cat "$key_file" 2>/dev/null || true)}
if [ -z "$key" ]; then
  echo "set LINEAR_API_KEY (plain or an op:// reference), or write the key to $key_file" >&2
  exit 1
fi
case "$key" in
op://*)
  key=$(op read "$key") || {
    echo "op read failed for $key -- is the op CLI installed and signed in?" >&2
    exit 1
  }
  ;;
esac

query='query {
  viewer {
    assignedIssues(
      first: 50
      orderBy: updatedAt
      filter: { state: { type: { nin: ["completed", "canceled"] } } }
    ) {
      nodes { identifier title url description gitBranchName state { name } }
    }
  }
}'

# A personal API key goes in the Authorization header as is, without "Bearer".
# --max-time keeps curl under the plugin's timeout_secs (default 15).
response=$(jq -n --arg query "$query" '{query: $query}' |
  curl -sS --fail --max-time 10 https://api.linear.app/graphql \
    -H 'Content-Type: application/json' \
    -H "Authorization: $key" \
    --data @-)

printf '%s\n' "$response" | jq '
  if .errors then error(.errors[0].message) else . end
  | {
      columns: ["Issue", "Title", "Status"],
      rows: [.data.viewer.assignedIssues.nodes[] | {
        cells: [.identifier, .title, .state.name],
        preview: "\(.title)\n\(.url)\n\n\(.description // "No description.")",
        # @sh quotes the branch name: it is external data run through sh -c.
        on_enter: "workmux add \(.gitBranchName | @sh)"
      }]
    }'
