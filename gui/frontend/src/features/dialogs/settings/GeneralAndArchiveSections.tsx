import { Show } from "solid-js";
import {
  type AppSettingsDto,
  type RowDensity,
  type ThemeMode,
  isTauri,
  pickDirectoryDialog,
} from "../../../ipc/client";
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
        <h3 class="settings-pane-title">Интерфейс</h3>
        <p class="settings-pane-desc">Внешний вид окна, плотность таблицы и поведение панелей при открытии архивов.</p>
      </div>

      <section class="settings-section">
        <div class="settings-row">
          <span class="settings-label">Тема оформления</span>
          <SegmentedControl<ThemeMode>
            ariaLabel="Тема оформления"
            value={props.settings.theme}
            onChange={(theme) => props.onPatch({ theme })}
            options={[
              { value: "system", label: "Системная" },
              { value: "light", label: "Светлая" },
              { value: "dark", label: "Тёмная" },
            ]}
          />
        </div>

        <div class="settings-row">
          <span class="settings-label">Плотность строк таблицы</span>
          <SegmentedControl<RowDensity>
            ariaLabel="Плотность строк таблицы"
            value={props.settings.rowDensity}
            onChange={(rowDensity) => props.onPatch({ rowDensity })}
            options={[
              { value: "compact", label: "Компактная" },
              { value: "normal", label: "Обычная" },
              { value: "comfortable", label: "Свободная" },
            ]}
          />
        </div>

        <div class="settings-row">
          <span class="settings-label">Кодировка имён по умолчанию</span>
          <select
            class="ui-select"
            style={{ width: "196px" }}
            aria-label="Кодировка имён файлов по умолчанию"
            value={props.settings.defaultEncoding}
            onChange={(e) => props.onPatch({ defaultEncoding: e.currentTarget.value })}
          >
            <option value="auto">Автоопределение</option>
            <option value="utf-8">UTF-8</option>
            <option value="cp866">CP866 (DOS)</option>
            <option value="windows-1251">Windows-1251</option>
            <option value="windows-1252">Windows-1252</option>
            <option value="cp437">CP437 (DOS)</option>
            <option value="shift-jis">Shift-JIS</option>
            <option value="gbk">GBK</option>
          </select>
        </div>
      </section>

      <section class="settings-section">
        <div class="insp-section-title">Панели при запуске</div>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.showTreeByDefault}
            onChange={(e) => props.onPatch({ showTreeByDefault: e.currentTarget.checked })}
          />
          <span>Открывать дерево каталогов при запуске</span>
        </label>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.showInspectorByDefault}
            onChange={(e) => props.onPatch({ showInspectorByDefault: e.currentTarget.checked })}
          />
          <span>Открывать панель инспектора и предпросмотра при запуске</span>
        </label>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.autoPreviewReadme}
            onChange={(e) => props.onPatch({ autoPreviewReadme: e.currentTarget.checked })}
          />
          <span>Автоматически показывать превью README в нижней панели инспектора</span>
        </label>
      </section>
    </>
  );
}

export function ExtractionSettingsSection(props: SettingsSectionProps) {
  const browseCustomDir = async () => {
    if (!isTauri()) return;
    const picked = await pickDirectoryDialog();
    if (picked) props.onPatch({ customExtractDir: picked });
  };

  return (
    <>
      <div class="settings-pane-header">
        <h3 class="settings-pane-title">Извлечение</h3>
        <p class="settings-pane-desc">Значения по умолчанию для быстрого извлечения и диалога распаковки.</p>
      </div>

      <section class="settings-section">
        <div class="grid-2">
          <Field label="Режим Smart Extract" forId="set-smart-extract">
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
              <option value="auto">Авто (без двойной папки)</option>
              <option value="always">Всегда в подпапку</option>
              <option value="never">Прямо в папку назначения</option>
            </select>
          </Field>

          <Field label="При совпадении имён" forId="set-overwrite">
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
              <option value="prompt">Спрашивать</option>
              <option value="always">Перезаписывать</option>
              <option value="skip">Пропускать</option>
              <option value="rename">Авто-переименование</option>
              <option value="newer">Только новее</option>
            </select>
          </Field>
        </div>

        <div class="settings-row">
          <span class="settings-label">Папка извлечения по умолчанию</span>
          <SegmentedControl<"beside" | "custom">
            ariaLabel="Папка извлечения по умолчанию"
            value={props.settings.defaultExtractDirMode}
            onChange={(defaultExtractDirMode) => props.onPatch({ defaultExtractDirMode })}
            options={[
              { value: "beside", label: "Рядом с архивом" },
              { value: "custom", label: "Указанная папка" },
            ]}
          />
        </div>

        <Show when={props.settings.defaultExtractDirMode === "custom"}>
          <div class="ui-input-row">
            <input
              class="ui-input"
              value={props.settings.customExtractDir}
              placeholder="~/Downloads"
              onInput={(e) => props.onPatch({ customExtractDir: e.currentTarget.value })}
            />
            <Button onClick={() => void browseCustomDir()}>
              <FolderInputIcon size={13} />
              <span>Обзор…</span>
            </Button>
          </div>
        </Show>
      </section>

      <section class="settings-section">
        <div class="insp-section-title">Обработка файлов</div>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.skipOsJunk}
            onChange={(e) => props.onPatch({ skipOsJunk: e.currentTarget.checked })}
          />
          <span>Пропускать служебный мусор ОС (__MACOSX, .DS_Store, Thumbs.db)</span>
        </label>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.preservePermissions}
            onChange={(e) => props.onPatch({ preservePermissions: e.currentTarget.checked })}
          />
          <span>Восстанавливать права доступа файлов (POSIX chmod)</span>
        </label>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.openFolderAfterExtract}
            onChange={(e) => props.onPatch({ openFolderAfterExtract: e.currentTarget.checked })}
          />
          <span>Открывать папку назначения после завершения распаковки</span>
        </label>
      </section>
    </>
  );
}

export function CompressionSettingsSection(props: SettingsSectionProps) {
  return (
    <>
      <div class="settings-pane-header">
        <h3 class="settings-pane-title">Сжатие</h3>
        <p class="settings-pane-desc">Параметры по умолчанию для создания новых архивов.</p>
      </div>

      <section class="settings-section">
        <Field label="Формат архива по умолчанию" forId="set-create-fmt">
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
            <option value="tar.zst">TAR + Zstd (.tar.zst) — быстрый</option>
            <option value="7z">7-Zip (.7z) — максимальное сжатие</option>
            <option value="zip">ZIP (.zip) — универсальная совместимость</option>
            <option value="tar.xz">TAR + XZ (.tar.xz)</option>
            <option value="tar.gz">TAR + Gzip (.tar.gz)</option>
            <option value="tar.zst.rsrar">Зашифрованный сейф (.tar.zst.rsrar)</option>
          </select>
        </Field>

        <Field label={`Уровень сжатия по умолчанию: L${props.settings.defaultCreateLevel}`} forId="set-create-lvl">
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
            <span>L0 — Без сжатия</span>
            <span>L5 — Баланс</span>
            <span>L9 — Максимум</span>
          </div>
        </Field>
      </section>

      <section class="settings-section">
        <div class="insp-section-title">Умное сжатие и защита</div>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.defaultSmartCompress}
            onChange={(e) => props.onPatch({ defaultSmartCompress: e.currentTarget.checked })}
          />
          <span>Smart Compression — хранить JPEG/PNG/MP4 и архивы без повторного сжатия</span>
        </label>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.defaultRespectGitignore}
            onChange={(e) => props.onPatch({ defaultRespectGitignore: e.currentTarget.checked })}
          />
          <span>Учитывать правила .gitignore при упаковке папок</span>
        </label>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.defaultEncryptHeaders}
            onChange={(e) => props.onPatch({ defaultEncryptHeaders: e.currentTarget.checked })}
          />
          <span>Шифровать имена файлов и заголовки при установке пароля</span>
        </label>
      </section>
    </>
  );
}
