#!/usr/bin/env bash
# Campagne de mutations des applications du bureau (« Fichiers »,
# « Matériel », « Notes ») et de ce que le bureau leur doit (fermeture
# consultée, titre, demandes). Elle accompagne la porte complète.
#
# Usage : outils/mutants-applications.sh <journal> [motif de noms]
# Un mutant à la fois, par outils/muter.sh ; bilan par
# outils/bilan-mutations.sh <journal> (code 0 seulement si tout est tué).
# MUTER_PREFIXE borne la mémoire et les cœurs (voir outils/muter.sh).
#
# C'est une liste écrite à la main de substitutions choisies, pas une
# campagne exhaustive : elle dit que ces fautes-là seraient vues.
set -u
cd "$(dirname "$0")/.." || exit 2
export MUTER_JOURNAL="${1:?usage : $0 <journal> [motif]}"
only="${2:-.}"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
B=crates/jaspe-bureau/src
NO=$B/notes.rs EX=$B/explorer.rs IV=$B/inventory.rs FI=$B/files.rs AP=$B/apps.rs
SS=crates/jaspe-desktop/src/session.rs LI=crates/jaspe-widgets/src/list.rs
TB=(-p jaspe-bureau)
TD=(-p jaspe-desktop)
TW=(-p jaspe-widgets --test list)
run() {
    local name=$1 file=$2 expr=$3
    shift 3
    [[ $name =~ $only ]] || return 0
    outils/muter.sh "$name" "$file" "$expr" "$@" >/dev/null 2>&1
}
# « Notes » : ne rien perdre.
run n-close-clean $NO 's/if !self\.dirty \{\n            return true;/if false {\n            return true;/' "${TB[@]}"
run n-close-hold $NO 's/self\.confirm\(ui, After::Close\);\n        false/self.confirm(ui, After::Close);\n        true/' "${TB[@]}"
run n-fail-dirty $NO 's/self\.dirty = true;\n                self\.mark\(ui\);\n                self\.say\(ui, &format!\("Pas enregistré/self.dirty = false;\n                self.mark(ui);\n                self.say(ui, \&format!("Pas enregistré/' "${TB[@]}"
run n-save-proceed $NO 's/if self\.store\(ui, &path\) \{/if !self.store(ui, \&path) {/' "${TB[@]}"
run n-saveas-proceed $NO 's/if self\.store\(ui, typed\.trim\(\)\) \{/if !self.store(ui, typed.trim()) {/' "${TB[@]}"
run n-proceed-close $NO 's/Some\(After::Close\) => self\.asks\.push\(ClientRequest::Close\),/Some(After::Close) => {}/' "${TB[@]}"
run n-open-dirty $NO 's/if self\.dirty \{\n            self\.confirm\(ui, After::Open\);/if false {\n            self.confirm(ui, After::Open);/' "${TB[@]}"
run n-open-keeps $NO 's/if self\.load\(ui, typed\.trim\(\)\) \{/if !self.load(ui, typed.trim()) {/' "${TB[@]}"
run n-cancel-after $NO 's/fn cancel\(&mut self, ui: &mut Ui<.static, .static>\) \{\n        self\.after = None;/fn cancel(\&mut self, ui: \&mut Ui<\x27static, \x27static>) {/' "${TB[@]}"
run n-title $NO 's/if title != self\.title \{/if false {/' "${TB[@]}"
run n-store-clean $NO 's/self\.path = Some\(String::from\(path\)\);\n                self\.dirty = false;/self.path = Some(String::from(path));/' "${TB[@]}"
# « Notes » : les lignes.
run n-insert-after $NO 's/i\.saturating_add\(1\)\.min\(self\.lines\.len\(\)\)/i.min(self.lines.len())/' "${TB[@]}"
run n-edit-replace $NO 's/\*line = typed;/line.push_str(\&typed);/' "${TB[@]}"
run n-edit-long $NO 's/if line\.len\(\) > MAX_FIELD_BYTES \{/if line.len() > usize::MAX {/' "${TB[@]}"
run n-load-big $NO 's/is_ok_and\(\|n\| n < size\)/is_ok_and(|n| n > size)/' "${TB[@]}"
run n-load-lines $NO 's/text\.lines\(\)\.count\(\) > MAX_LINES/text.lines().count() > usize::MAX/' "${TB[@]}"
run n-load-binary $NO 's/let Some\(text\) = text_of\(&bytes\) else \{/let Some(text) = core::str::from_utf8(\&bytes).ok().or(Some("")) else {/' "${TB[@]}"
run n-delete-focus $NO 's/&& ui\.focused\(\) == Some\(self\.list\)\n//' "${TB[@]}"
run n-no-service $NO 's/if self\.files\.is_none\(\) \{\n            self\.say\(ui, NO_SERVICE\);\n            return false;/if false {\n            self.say(ui, NO_SERVICE);\n            return false;/' "${TB[@]}"
# « Fichiers ».
run e-txt $EX 's/end\.eq_ignore_ascii_case\("\.txt"\)/end.eq_ignore_ascii_case(".log")/' "${TB[@]}"
run e-txt-len $EX 's/name\.len\(\) > 4\n/name.len() > 40\n/' "${TB[@]}"
run e-f2 $EX 's/Key::F2 if !mods\.ctrl/Key::F2 if mods.ctrl/' "${TB[@]}"
run e-delete-confirm $EX 's/if !confirmed \{/if false {/' "${TB[@]}"
run e-delete-name $EX 's/self\.pending == Some\(Pending::Delete\(name\.clone\(\)\)\)/matches!(self.pending, Some(Pending::Delete(_)))/' "${TB[@]}"
run e-refuse-dead $EX 's/if error != FilesError::Unavailable \{/if true {/' "${TB[@]}"
run e-ask-notes $EX 's/self\.ask = Some\(ClientRequest::Launch\(NOTES\)\);//' "${TB[@]}"
run f-name-dot $FI 's/&& name != "\.\."/\&\& name != "..."/' "${TB[@]}"
run f-name-slash $FI 's/c == .\/. \|\| c\.is_control\(\)/c.is_control()/' "${TB[@]}"
run f-path-len $FI 's/path\.len\(\) <= MAX_PATH && \(path\.is_empty\(\)/path.len() < MAX_PATH \&\& (path.is_empty()/' "${TB[@]}"
run f-text-control $FI 's/c\.is_control\(\) && !matches!\(c, .\\n. \| .\\r. \| .\\t.\)/c.is_control() \&\& !matches!(c, \x27\\n\x27 | \x27\\r\x27 | \x27\\t\x27 | \x27\\0\x27)/' "${TB[@]}"
run f-read-offset $FI 's/let offset = u64::try_from\(len\)\.unwrap_or\(u64::MAX\);/let offset = 0u64;/' "${TB[@]}"
# « Matériel ».
run i-class-sub $IV 's/c\.1\.is_none_or\(\|s\| s == sub\)/c.1.is_none_or(|_| true)/' "${TB[@]}"
run i-class-if $IV 's/c\.2\.is_none_or\(\|i\| i == interface\)/c.2.is_none_or(|_| true)/' "${TB[@]}"
run i-vendor $IV 's/find\(\|v\| v\.0 == vendor\)/find(|v| v.0 != vendor)/' "${TB[@]}"
run i-hex-len $IV 's/\(text\.len\(\) == digits && /(text.len() <= digits \&\& /' "${TB[@]}"
run i-trailing $IV 's/if parts\.next\(\)\.is_some\(\) \{\n        return None;/if false {\n        return None;/' "${TB[@]}"
run i-driver $IV 's/\(Some\("driver"\), Some\(name\), None\) if !name\.is_empty\(\) => Some\(name\),/(Some(_), Some(name), None) if !name.is_empty() => Some(name),/' "${TB[@]}"
run i-empty $IV 's/if empty \{\n            rows\.push/if false {\n            rows.push/' "${TB[@]}"
run i-pci-only $IV 's/if section == Section::Pci \{/if true {/' "${TB[@]}"
run i-max-lines $IV 's/if out\.len\(\) < MAX_LINES \{/if out.len() <= MAX_LINES {/' "${TB[@]}"
# Le bureau : fermeture consultée, titre, demandes.
run ss-consult $SS 's/\.is_none_or\(\|c\| c\.2\.may_close\(\)\)/.is_none_or(|_| true)/' "${TD[@]}"
run ss-power-held $SS 's/None if self\.requests\.len\(\) < MAX_REQUESTS => \{\n                                self\.requests\.push\(Request::PowerOff\);\n                            \}\n                            None => \{\}/_ => self.requests.push(Request::PowerOff),/' "${TD[@]}"
run ss-power-focus $SS 's/Some\(window\) => match self\.desktop\.focus_window\(window\) \{/Some(window) => match Ok::<(), DesktopError>(drop(window)) {/' "${TD[@]}"
run ss-power-closes $SS 's/if !self\.consult\(window\)\? && held\.is_none\(\) \{\n                                held = Some\(window\);\n                            \}/if !self.consult(window)? \&\& held.is_none() {\n                                held = Some(window);\n                            } else {\n                                self.close(window)?;\n                            }/' "${TD[@]}"
run ss-title $SS 's/ClientRequest::Title\(title\) => match self\.desktop\.set_title\(window, &title\) \{/ClientRequest::Title(title) => match Ok::<(), DesktopError>(drop(title)) {/' "${TD[@]}"
run ss-closing $SS 's/self\.closing\.push\(window\);//' "${TD[@]}"
run ss-asked $SS 's/ClientRequest::Launch\(app\) if self\.asked\.len\(\) < MAX_REQUESTS => \{\n                    self\.asked\.push\(app\);/ClientRequest::Launch(app) if self.asked.len() < MAX_REQUESTS => {\n                    drop(app);/' "${TD[@]}"
run ap-held $AP 's/self\.held = !self\.app\.close\(&mut self\.ui\);/self.held = self.app.close(\&mut self.ui);/' "${TB[@]}"
run l-second-click $LI 's/Some\(i\) if self\.selected == Some\(i\) => \{/Some(i) if false \&\& self.selected == Some(i) => {/' "${TW[@]}"
