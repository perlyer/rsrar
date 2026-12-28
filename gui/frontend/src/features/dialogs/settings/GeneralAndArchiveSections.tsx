import { For, Show } from "solid-js";
import {
  type AppSettingsDto,
  type RowDensity,
  type ThemeMode,
  isTauri,
  pickDirectoryDialog,
} from "../../../ipc/client";
import { ENCODINGS } from "../../../ipc/formatters";
import type { LanguageMode } from "../../../ipc/types";
import { tr } from "../../../stores/i18n";
import { FolderInputIcon } from "../../../ui/icons";
import { Button, Field, SegmentedControl } from "../../../ui/primitives";

export interface SettingsSectionProps {
  settings: AppSettingsDto;
  onPatch: (patch: Partial<AppSettingsDto>) => void;
}

export function GeneralSettingsSection(props: SettingsSectionProps) {
  return (
    <>
      <div class="settings-pane-header">
        <h3 class="settings-pane-title">{tr("Interface", "Интерфейс")}</h3>
        <p class="settings-pane-desc">
          {tr(
            "Language, theme, table row density, and workspace panel defaults.",
            "Язык, внешний вид окна, плотность таблицы и поведение панелей при открытии архивов.",
          )}
        </p>
      </div>

      <section class="settings-section">
        <div class="settings-row">
          <span class="settings-label">{tr("Language", "Язык интерфейса")}</span>
          <SegmentedControl<LanguageMode>
            ariaLabel={tr("Language", "Язык интерфейса")}
            value={props.settings.language}
            onChange={(language) => props.onPatch({ language })}
            options={[
              { value: "auto", label: tr("Auto", "Авто") },
              { value: "en", label: "English" },
              { value: "ru", label: "Русский" },
            ]}
          />
        </div>

        <div class="settings-row">
          <span class="settings-label">{tr("Appearance", "Тема оформления")}</span>
          <SegmentedControl<ThemeMode>
            ariaLabel={tr("Appearance", "Тема оформления")}
            value={props.settings.theme}
            onChange={(theme) => props.onPatch({ theme })}
            options={[
              { value: "system", label: tr("System", "Системная") },
              { value: "light", label: tr("Light", "Светлая") },
              { value: "dark", label: tr("Dark", "Тёмная") },
            ]}
          />
        </div>

        <div class="settings-row">
          <span class="settings-label">{tr("Interface scale", "Масштаб интерфейса")}</span>
          <SegmentedControl<string>
            ariaLabel={tr("Interface scale", "Масштаб интерфейса")}
            value={String(props.settings.uiScale || 100)}
            onChange={(v) => props.onPatch({ uiScale: Number(v) })}
            options={[
              { value: "90", label: "90%" },
              { value: "100", label: "100%" },
              { value: "110", label: "110%" },
              { value: "125", label: "125%" },
              { value: "140", label: "140%" },
            ]}
          />
        </div>

        <div class="settings-row">
          <span class="settings-label">{tr("Table row density", "Плотность строк таблицы")}</span>
          <SegmentedControl<RowDensity>
            ariaLabel={tr("Table row density", "Плотность строк таблицы")}
            value={props.settings.rowDensity}
            onChange={(rowDensity) => props.onPatch({ rowDensity })}
            options={[
              { value: "compact", label: tr("Compact", "Компактная") },
              { value: "normal", label: tr("Normal", "Обычная") },
              { value: "comfortable", label: tr("Comfortable", "Свободная") },
            ]}
          />
        </div>

        <div class="settings-row">
          <span class="settings-label">{tr("Default filename encoding", "Кодировка имён по умолчанию")}</span>
          <select
            class="ui-select"
            style={{ width: "196px" }}
            aria-label={tr("Default filename encoding", "Кодировка имён файлов по умолчанию")}
            value={props.settings.defaultEncoding}
            onChange={(e) => props.onPatch({ defaultEncoding: e.currentTarget.value })}
          >
            <option value="auto">{tr("Auto-detect", "Автоопределение")}</option>
            <For each={ENCODINGS}>{([v, l]) => <option value={v}>{l}</option>}</For>
          </select>
        </div>
      </section>

      <section class="settings-section">
        <div class="insp-section-title">{tr("Panels on startup", "Панели при запуске")}</div>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.showTreeByDefault}
            onChange={(e) => props.onPatch({ showTreeByDefault: e.currentTarget.checked })}
          />
          <span>{tr("Show folder tree sidebar on startup", "Открывать дерево каталогов при запуске")}</span>
        </label>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.showInspectorByDefault}
            onChange={(e) => props.onPatch({ showInspectorByDefault: e.currentTarget.checked })}
          />
          <span>{tr("Show inspector & preview pane on startup", "Открывать панель инспектора и предпросмотра при запуске")}</span>
        </label>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.autoPreviewReadme}
            onChange={(e) => props.onPatch({ autoPreviewReadme: e.currentTarget.checked })}
          />
          <span>{tr("Automatically render README preview in inspector", "Автоматически показывать превью README в нижней панели инспектора")}</span>
        </label>
      </section>
    </>
  );
}

export function ExtractionSettingsSection(props: SettingsSectionProps) {
  const browseCustomDir = async () => {
    if (!isTauri()) return;
    try {
      const picked = await pickDirectoryDialog();
      if (picked) props.onPatch({ customExtractDir: picked });
    } catch {
      // Ignore canceled or unavailable directory dialog.
    }
  };

  return (
    <>
      <div class="settings-pane-header">
        <h3 class="settings-pane-title">{tr("Extraction", "Извлечение")}</h3>
        <p class="settings-pane-desc">
          {tr(
            "Default behavior for Smart Extract and the extraction dialog.",
            "Значения по умолчанию для быстрого извлечения и диалога распаковки.",
          )}
        </p>
      </div>

      <section class="settings-section">
        <div class="grid-2">
          <Field label={tr("Smart Extract mode", "Режим Smart Extract")} forId="set-smart-extract">
            <select
              id="set-smart-extract"
              class="ui-select"
              value={props.settings.defaultSmartExtract}
              onChange={(e) =>
                props.onPatch({
                  defaultSmartExtract: e.currentTarget.value as AppSettingsDto["defaultSmartExtract"],
                })
              }
            >
              <option value="auto">{tr("Auto (no nested folder)", "Авто (без двойной папки)")}</option>
              <option value="always">{tr("Always create subfolder", "Всегда в подпапку")}</option>
              <option value="never">{tr("Directly into destination", "Прямо в папку назначения")}</option>
            </select>
          </Field>

          <Field label={tr("On filename conflict", "При совпадении имён")} forId="set-overwrite">
            <select
              id="set-overwrite"
              class="ui-select"
              value={props.settings.defaultOverwrite}
              onChange={(e) =>
                props.onPatch({
                  defaultOverwrite: e.currentTarget.value as AppSettingsDto["defaultOverwrite"],
                })
              }
            >
              <option value="prompt">{tr("Ask first", "Спрашивать")}</option>
              <option value="always">{tr("Overwrite", "Перезаписывать")}</option>
              <option value="skip">{tr("Skip", "Пропускать")}</option>
              <option value="rename">{tr("Auto-rename", "Авто-переименование")}</option>
              <option value="newer">{tr("Only newer", "Только новее")}</option>
              <option value="fail">{tr("Fail on conflict", "Ошибка при конфликте")}</option>
            </select>
          </Field>
        </div>

        <div class="settings-row">
          <span class="settings-label">{tr("Default destination folder", "Папка извлечения по умолчанию")}</span>
          <SegmentedControl<"beside" | "custom">
            ariaLabel={tr("Default destination folder", "Папка извлечения по умолчанию")}
            value={props.settings.defaultExtractDirMode}
            onChange={(defaultExtractDirMode) => props.onPatch({ defaultExtractDirMode })}
            options={[
              { value: "beside", label: tr("Beside archive", "Рядом с архивом") },
              { value: "custom", label: tr("Custom folder", "Указанная папка") },
            ]}
          />
        </div>

        <Show when={props.settings.defaultExtractDirMode === "custom"}>
          <div class="ui-input-row">
            <input
              class="ui-input"
              aria-label={tr("Custom destination folder", "Папка извлечения по умолчанию")}
              value={props.settings.customExtractDir}
              placeholder="~/Downloads"
              onInput={(e) => props.onPatch({ customExtractDir: e.currentTarget.value })}
            />
            <Button onClick={() => void browseCustomDir()}>
              <FolderInputIcon size={13} />
              <span>{tr("Browse…", "Обзор…")}</span>
            </Button>
          </div>
        </Show>
      </section>

      <section class="settings-section">
        <div class="insp-section-title">{tr("File handling", "Обработка файлов")}</div>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.skipOsJunk}
            onChange={(e) => props.onPatch({ skipOsJunk: e.currentTarget.checked })}
          />
          <span>{tr("Skip OS metadata clutter (__MACOSX, .DS_Store, Thumbs.db)", "Пропускать служебный мусор ОС (__MACOSX, .DS_Store, Thumbs.db)")}</span>
        </label>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.preservePermissions}
            onChange={(e) => props.onPatch({ preservePermissions: e.currentTarget.checked })}
          />
          <span>{tr("Restore POSIX file permissions (chmod)", "Восстанавливать права доступа файлов (POSIX chmod)")}</span>
        </label>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.openFolderAfterExtract}
            onChange={(e) => props.onPatch({ openFolderAfterExtract: e.currentTarget.checked })}
          />
          <span>{tr("Reveal destination folder after extraction", "Открывать папку назначения после завершения распаковки")}</span>
        </label>
      </section>
    </>
  );
}

export function CompressionSettingsSection(props: SettingsSectionProps) {
  return (
    <>
      <div class="settings-pane-header">
        <h3 class="settings-pane-title">{tr("Compression", "Сжатие")}</h3>
        <p class="settings-pane-desc">
          {tr("Default parameters when creating new archives.", "Параметры по умолчанию для создания новых архивов.")}
        </p>
      </div>

      <section class="settings-section">
        <Field label={tr("Default archive format", "Формат архива по умолчанию")} forId="set-create-fmt">
          <select
            id="set-create-fmt"
            class="ui-select"
            value={props.settings.defaultCreateFormat}
            onChange={(e) =>
              props.onPatch({
                defaultCreateFormat: e.currentTarget.value as AppSettingsDto["defaultCreateFormat"],
              })
            }
          >
            <option value="tar.zst">{tr("TAR + Zstd (.tar.zst) — fast", "TAR + Zstd (.tar.zst) — быстрый")}</option>
            <option value="7z">{tr("7-Zip (.7z) — maximum ratio", "7-Zip (.7z) — максимальное сжатие")}</option>
            <option value="zip">{tr("ZIP (.zip) — universal compatibility", "ZIP (.zip) — универсальная совместимость")}</option>
            <option value="tar.xz">TAR + XZ (.tar.xz)</option>
            <option value="tar.gz">TAR + Gzip (.tar.gz)</option>
            <option value="tar.zst.rsrar">{tr("Encrypted Vault (.tar.zst.rsrar)", "Зашифрованный сейф (.tar.zst.rsrar)")}</option>
          </select>
        </Field>

        <Field
          label={tr(
            `Default compression level: L${props.settings.defaultCreateLevel}`,
            `Уровень сжатия по умолчанию: L${props.settings.defaultCreateLevel}`,
          )}
          forId="set-create-lvl"
        >
          <input
            id="set-create-lvl"
            type="range"
            class="ui-range"
            min="0"
            max="9"
            step="1"
            value={props.settings.defaultCreateLevel}
            onInput={(e) => props.onPatch({ defaultCreateLevel: Number(e.currentTarget.value) })}
          />
          <div style={{ display: "flex", "justify-content": "space-between", "font-size": "10.5px", color: "var(--text-muted)" }}>
            <span>{tr("L0 — Store", "L0 — Без сжатия")}</span>
            <span>{tr("L5 — Balanced", "L5 — Баланс")}</span>
            <span>{tr("L9 — Ultra", "L9 — Максимум")}</span>
          </div>
        </Field>
      </section>

      <section class="settings-section">
        <div class="insp-section-title">{tr("Smart compression & encryption", "Умное сжатие и защита")}</div>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.defaultSmartCompress}
            onChange={(e) => props.onPatch({ defaultSmartCompress: e.currentTarget.checked })}
          />
          <span>{tr("Smart Compression — store JPEG/PNG/MP4 & nested archives uncompressed", "Smart Compression — хранить JPEG/PNG/MP4 и архивы без повторного сжатия")}</span>
        </label>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.defaultRespectGitignore}
            onChange={(e) => props.onPatch({ defaultRespectGitignore: e.currentTarget.checked })}
          />
          <span>{tr("Respect .gitignore rules when packing directories", "Учитывать правила .gitignore при упаковке папок")}</span>
        </label>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.defaultEncryptHeaders}
            onChange={(e) => props.onPatch({ defaultEncryptHeaders: e.currentTarget.checked })}
          />
          <span>{tr("Encrypt filenames and headers when a password is set", "Шифровать имена файлов и заголовки при установке пароля")}</span>
        </label>
      </section>
    </>
  );
}
