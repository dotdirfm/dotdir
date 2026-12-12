use super::*;
use dotdir_archive_api::{Changes, Password as Secret};
use std::collections::BTreeSet;

pub(super) fn append(
    writer: &mut ArchiveWriter<&mut dyn WriteSeek>,
    input: &Input<'_>,
    entry: ArchiveEntry,
    password: Option<&[u8]>,
    method: &EncoderConfiguration,
) -> Result<()> {
    if let Some(contents) = &input.contents {
        if let Some(secret) = password {
            writer.set_content_methods(encrypted_methods(secret, method)?);
        }
        contents(&mut |source| {
            let written = writer.push_archive_entry(entry.clone(), Some(source))?;
            ensure!(
                written.size == input.size,
                "7z input changed size: {}",
                entry.name
            );
            Ok(())
        })?;
    } else {
        writer.push_archive_entry::<io::Empty>(entry, None)?;
    }
    Ok(())
}

impl SevenZipReader {
    // Refuse ambiguous encryption policies. A rewrite must never silently expose
    // names or contents, or change which password unlocks an existing member.
    fn rewrite_secret(&self, access: &dyn PasswordAccess) -> Result<Option<Secret>> {
        let mut secret = if self.encrypted_header {
            Some(access.unlock(Path::new(""), &mut |bytes| match parse(
                &self.source,
                &decode_password(bytes)?,
                access,
            ) {
                Ok(_) => Ok(true),
                Err(error) => check_password_error(error, access),
            })?)
        } else {
            None
        };
        let mut seen = BTreeSet::new();
        let mut plain = false;
        for (path, &index) in &self.members {
            let file = &self.archive.files[index];
            if !file.has_stream {
                continue;
            }
            let block = self.block(index).context("Missing 7z compression block")?;
            if !seen.insert(block) {
                continue;
            }
            if !self.archive.is_file_encrypted(index) {
                plain = true;
                continue;
            }
            access.check_cancelled()?;
            if let Some(bytes) = &secret {
                ensure!(
                    self.verify_password(block, file, bytes, access)?,
                    "Cannot edit a 7z archive with different passwords"
                );
            } else {
                secret = Some(access.unlock(Path::new(path), &mut |bytes| {
                    self.verify_password(block, file, bytes, access)
                })?);
            }
        }
        ensure!(
            !plain || secret.is_none(),
            "Cannot edit a 7z archive with mixed encryption"
        );
        Ok(secret)
    }

    pub(super) fn apply_changes(
        &self,
        changes: Changes<'_>,
        access: &dyn PasswordAccess,
        output: &mut dyn WriteSeek,
    ) -> Result<()> {
        access.check_cancelled()?;
        ensure!(
            self.members.len() == self.archive.files.len(),
            "Cannot safely rewrite unsupported 7z entries"
        );
        let mut source = self.source.clone().checked(access);
        // Rebuilding just the archive would discard executable stubs or appended data.
        let mut header = [0; 32];
        source.read_exact(&mut header)?;
        let offset = u64::from_le_bytes(header[12..20].try_into().unwrap());
        let size = u64::from_le_bytes(header[20..28].try_into().unwrap());
        ensure!(
            header.starts_with(b"7z\xbc\xaf\x27\x1c")
                && offset.checked_add(size).and_then(|n| n.checked_add(32))
                    == Some(self.source.len()),
            "Cannot safely edit a wrapped or incomplete 7z archive"
        );
        let secret = self.rewrite_secret(access)?;
        let password = secret.as_deref().map(Vec::as_slice);
        let key = password
            .map(decode_password)
            .transpose()?
            .unwrap_or_else(Password::empty);
        let method: EncoderConfiguration = Lzma2Options::from_level(5).into();
        let mut writer = ArchiveWriter::new(output)?;
        writer.set_content_methods(vec![method.clone()]);
        let mut replacements = BTreeSet::new();
        for input in changes.write {
            ensure!(
                replacements.insert(member_name(&input.path)?.into_owned()),
                "Duplicate 7z replacement"
            );
        }
        let mut retained = BTreeSet::new();
        let mut blocks = vec![(false, false); self.archive.blocks.len()];
        for (path, &index) in &self.members {
            access.check_cancelled()?;
            let entry = &self.archive.files[index];
            let keep = !replacements.contains(path)
                && !changes
                    .remove
                    .iter()
                    .any(|root| Path::new(path).starts_with(root));
            if entry.has_stream {
                let block = self.block(index).context("Missing 7z compression block")?;
                let (kept, removed) = blocks.get_mut(block).context("Invalid 7z block")?;
                if keep {
                    *kept = true;
                    retained.insert(entry.name.as_str());
                } else {
                    *removed = true;
                }
            } else if keep {
                writer.push_archive_entry::<io::Empty>(entry.clone(), None)?;
            }
        }
        for (block, (keep, changed)) in blocks.into_iter().enumerate() {
            access.check_cancelled()?;
            if !keep {
                continue;
            }
            if !changed {
                writer.push_raw_block(&self.archive, block, &mut source, |entry| {
                    entry.name.clone()
                })?;
                continue;
            }
            // Decode a partially retained solid block once. The decoder drains
            // skipped streams and checks sizes and CRCs between members.
            let mut failure = None;
            self.decoder(block, &key, &mut source)
                .for_each_entries(&mut |entry, stream| {
                    if !entry.has_stream || !retained.contains(entry.name.as_str()) {
                        return Ok(true);
                    }
                    let result = (|| -> Result<()> {
                        access.check_cancelled()?;
                        if let Some(bytes) = password {
                            writer.set_content_methods(encrypted_methods(bytes, &method)?);
                        }
                        let written = writer.push_archive_entry(entry.clone(), Some(stream))?;
                        ensure!(written.size == entry.size, "Truncated 7z member");
                        Ok(())
                    })();
                    failure = result.err();
                    Ok(failure.is_none())
                })?;
            if let Some(error) = failure {
                return Err(error);
            }
        }
        for input in changes.write {
            access.check_cancelled()?;
            let mut entry = output_entry(input)?;
            if let Some(&index) = self.members.get(&entry.name) {
                let old = &self.archive.files[index];
                if entry_kind(old) == entry_kind(&entry) {
                    if input.unix_mode.is_none() {
                        entry.windows_attributes = old.windows_attributes;
                        entry.has_windows_attributes = old.has_windows_attributes;
                    }
                    entry.creation_date = old.creation_date;
                    entry.has_creation_date = old.has_creation_date;
                    if input.modified.is_none() {
                        entry.has_last_modified_date = true;
                        entry.last_modified_date = NtTime::try_from(std::time::SystemTime::now())
                            .ok()
                            .context("Invalid system time")?;
                    }
                }
            }
            append(&mut writer, input, entry, password, &method)?;
        }
        if let Some(bytes) = password {
            let empty = retained.is_empty() && changes.write.iter().all(|i| i.contents.is_none());
            writer.set_encrypt_header(self.encrypted_header || empty);
            writer.set_content_methods(encrypted_methods(bytes, &method)?);
        }
        access.check_cancelled()?;
        writer.finish()?;
        Ok(())
    }
}
