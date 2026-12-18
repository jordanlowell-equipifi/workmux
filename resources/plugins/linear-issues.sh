#!/bin/sh
# Linear issues assigned to you, as a workmux dashboard plugin tab.
#
# Prints the JSON that workmux reads from a plugin's stdout: one row per open
# issue, its description as the preview, and Enter running `workmux add` with
# the branch name Linear suggests for the issue.
#
# Setup:
#   1. Create a personal API key in Linear (Settings > Security & access).
#   2. Export LINEAR_API_KEY, or write the key to
#      ~/.config/workmux/linear-api-key. A dashboard opened in a tmux popup
#      gets the tmux server's environment, not your shell's.
#   3. Copy this script, make it executable, and add it to
#      ~/.config/workmux/config.yaml:
#
#        dashboard:
#          plugins:
#            - name: Linear
#              command: ~/.config/workmux/plugins/linear-issues.sh
#
# Requires curl and jq.
set -eu

key_file=${LINEAR_API_KEY_FILE:-$HOME/.config/workmux/linear-api-key}
key=${LINEAR_API_KEY:-$(cat "$key_file" 2>/dev/null || true)}
if [ -z "$key" ]; then
  echo "set LINEAR_API_KEY or write the key to $key_file" >&2
  exit 1
fi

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
