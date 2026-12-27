// ui/src/api/credentials.ts
// Secure credential storage using the system keyring

import { invoke } from "@tauri-apps/api/core";

/**
 * Retrieve a credential from the system keyring.
 * @param profileId - The IO profile ID
 * @param field - The credential field name
 * @returns The secret value, or null if not found
 */
export async function getCredential(
  profileId: string,
  field: string
): Promise<string | null> {
  return await invoke<string | null>("get_credential", { profileId, field });
}

/**
 * Delete a credential from the system keyring.
 * @param profileId - The IO profile ID
 * @param field - The credential field name
 */
export async function deleteCredential(
  profileId: string,
  field: string
): Promise<void> {
  await invoke("delete_credential", { profileId, field });
}

/**
 * Fields that should be stored securely in the keyring.
 * When saving a profile, these fields are extracted and stored separately.
 * Mirrored by `SECURE_FIELDS` in `crates/wiretap-app/src/credentials.rs`, which sweeps
 * this same list when deleting or migrating a profile's secrets.
 */
export const SECURE_FIELDS = ["password", "token", "api_key", "secret"] as const;
