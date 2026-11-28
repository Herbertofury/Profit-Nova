export const BACKUP_EXAMPLE = {
  "schemaVersion": 1,
  "title": "Prove one file comes back from backup",
  "audience": "Home users and technicians doing a quick, non-destructive backup spot-check.",
  "objective": "Restore a harmless test file to a temporary folder and compare it with the original without touching your live files.",
  "rightsNote": "Record your own desktop with a synthetic document. Use original narration; crop out account names, private paths, and client data.",
  "syntheticMediaReview": false,
  "shots": [
    {"seconds": 8, "visual": "Show two empty folders named Backup Test and Restore Test; zoom on the separate paths.", "narration": "A backup isn't proven until a file comes back. We'll test one harmless file without overwriting anything."},
    {"seconds": 9, "visual": "Create an original text file in Backup Test; show a known short text and note its expected hash.", "narration": "Make a test note that contains no private information. Record its size and, if possible, its SHA-256."},
    {"seconds": 11, "visual": "Show the backup history where the test note is present. Keep private entries offscreen.", "narration": "Confirm your backup job actually includes that file. Write down the backup date and location."},
    {"seconds": 12, "visual": "Show Restore Test as the selected destination. Point away from the original folder before continuing.", "narration": "Restore it to a separate empty folder. Stop if the restore asks to replace the original."},
    {"seconds": 10, "visual": "Open both notes side by side. Show the two hashes are identical, with personal paths out of frame.", "narration": "Open the restored note and compare it. A matching hash confirms these exact bytes came back."}
  ],
  "checklist": [
    "Choose a small test file with no customer or personal data.",
    "Record the backup date, the file size, and its SHA-256 if available.",
    "Confirm the backup actually contains the test file.",
    "Restore to a separate empty folder. Do not overwrite the live copy.",
    "Open the restored file and compare its size and, ideally, SHA-256.",
    "Record the result. One successful sample does not prove every file or device can be restored."
  ]
}
