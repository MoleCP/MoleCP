# 0024 One-time codes (OTP / 2FA) are their own askpass kind and never saved
**Status:** accepted (2026-11-17)
**Context:** Keyboard-interactive code prompts ("Verification code:", "OTP:", "One-time password (OATH)…") were treated
as passphrases (or, when the prompt said "password", as the server password – a code would have replaced the saved
password). Saving or auto-sending a one-time value is always wrong.
**Decision:** `molecp_ssh::askpass::is_one_time_code_prompt` → kind `code`: own dialog "One-time code" (visible input, no "Remember in
Keychain"), never cached, never sent automatically, not serialized with the security key. Key prompts are excluded
first ("passphrase", "PIN for " – the security key's "Enter PIN for ED25519-SK key …" and PKCS#11 PINs keep their
logic); the "(user@host)" prefix is ignored, so a login named "otp" stays a password. Keywords: phrases
(verification code, one-time, two-factor, security/authentication/access/sms code) and words (otp, totp, hotp, 2fa,
mfa, passcode, token). Covered by `--self-test`.
**Consequences:** A combined "Password + OTP:" prompt is a code (never saved) – correct, the value changes each time.
A code prompt with none of the keywords stays a passphrase prompt as before.
