import { useEffect, useState } from 'react';
import { useI18n } from '../lib/i18n';
import { Download, FolderOpen, ShieldCheck } from 'lucide-react';
import { dirname, sep } from '@tauri-apps/api/path';
import { save } from '@tauri-apps/plugin-dialog';
import { openPath } from '@tauri-apps/plugin-opener';
import { api } from '../services/api';

export default function DatabaseBackup({ notify }: { notify: (message: string) => void }) {
  const { t } = useI18n();
  const [rootDir, setRootDir] = useState<string | null>(null);
  useEffect(() => {
    let mounted = true;
    api.storageInfo().then((storage) => { if (mounted) setRootDir(storage.rootDir); }).catch(() => undefined);
    return () => { mounted = false; };
  }, []);
  const [busy, setBusy] = useState(false);
  const [directory, setDirectory] = useState<string | null>(null);
  const backup = async () => {
    setBusy(true);
    try {
      const storage = await api.storageInfo();
      const date = new Date().toISOString().slice(0, 19).replace(/[:T]/g, '-');
      const separator = sep();
      const slash = /[\\/]$/.test(storage.exportDir) ? '' : separator;
      const path = await save({
        defaultPath: `${storage.exportDir}${slash}oji-data-${date}.zip`,
        filters: [{ name: t('OJ Insight 数据库备份'), extensions: ['zip'] }],
      });
      if (!path) return;
      await api.createDatabaseBackup(path);
      setDirectory(await dirname(path));
      notify(t('数据库备份已完成并通过完整性检查'));
    } catch (error) { notify(String(error)); }
    finally { setBusy(false); }
  };
  return <section className="panel personal-export-panel database-backup-panel">
    <div className="preference-heading"><ShieldCheck size={18} /><div><h2>{t('备份本机数据库')}</h2><p>{t('保存账号、提交、题单、比赛和训练记录的数据库快照。')}</p></div></div>
    <div className="personal-export-body">
      {rootDir && <div className="personal-export-summary">
        <div><strong>{t('本机数据目录')}</strong><span>{rootDir}</span></div>
        <button className="primary" onClick={() => void openPath(rootDir).catch((error) => notify(String(error)))}><FolderOpen size={15} />{t('打开数据目录')}</button>
      </div>}
      <p>{t('备份包含 Cookie 等凭据，请勿公开上传。')}</p>
      <p>{t('完整迁移：退出应用后复制整个 OJ Insight 目录。')}</p>
      <p>{t('恢复数据库：退出应用，备份原 data 文件夹，再从 ZIP 解出 data/oj-insight.sqlite3。')}</p>
      <div className="personal-export-actions">
        <button className="primary" disabled={busy} onClick={() => void backup()}><Download size={15} />{busy ? t('备份中…') : t('创建数据库备份')}</button>
        {directory && <button onClick={() => void openPath(directory).catch((error) => notify(String(error)))}><FolderOpen size={15} />{t('打开备份位置')}</button>}
      </div>
    </div>
  </section>;
}
