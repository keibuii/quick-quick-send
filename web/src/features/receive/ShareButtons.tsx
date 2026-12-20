import { t } from '../../lib/i18n';
import { Button } from '../../ui/controls';
import type { IconName } from '../../ui/Icon';
import { isMedia } from './media';
import { idsOf, type SavableFile, type SaveActions } from './use-save';

interface ShareGroup {
  files: readonly SavableFile[];
  icon: IconName;
  label: (count: number) => string;
  againLabel: string;
}

interface ShareButtonsProps {
  files: readonly SavableFile[];
  actions: SaveActions;
  onList: () => void;
}

/**
 * For iPhones, whose share sheet takes several files at once. Photos never go
 * together with other files: "Save Items" silently drops what is not a photo
 * or video.
 */
export function ShareButtons({ files, actions, onList }: ShareButtonsProps) {
  const groups = shareGroups(files);
  const waiting = groups.filter((g) => !isSaved(g));
  const ordered = [...waiting, ...groups.filter(isSaved)];
  const listFirst = actions.failed;
  const listButton = (
    <Button icon="file" quiet={!listFirst} onClick={onList}>
      {t('receive.each')}
    </Button>
  );
  return (
    <>
      {listFirst && listButton}
      {ordered.map((group) => (
        <GroupButton
          key={group.icon}
          group={group}
          quiet={listFirst || group !== waiting[0]}
          actions={actions}
        />
      ))}
      {!listFirst && listButton}
    </>
  );
}

/** The share sheet has no button of its own that says "save" for these files. */
export function needsFilesHint(files: readonly SavableFile[]): boolean {
  const unsaved = files.filter((f) => !f.saved);
  return unsaved.length > 0 && !unsaved.some((f) => isMedia(f.info));
}

function GroupButton({
  group: { files, icon, label, againLabel },
  quiet,
  actions,
}: {
  group: ShareGroup;
  quiet: boolean;
  actions: SaveActions;
}) {
  const unsaved = files.filter((f) => !f.saved);
  const again = unsaved.length === 0;
  return (
    <Button
      icon={again ? 'retry' : icon}
      quiet={quiet}
      onClick={() => void actions.save(idsOf(again ? files : unsaved))}
    >
      {again ? againLabel : label(unsaved.length)}
    </Button>
  );
}

function isSaved({ files }: ShareGroup): boolean {
  return files.every((f) => f.saved);
}

function shareGroups(files: readonly SavableFile[]): ShareGroup[] {
  const media = files.filter((f) => isMedia(f.info));
  const others = files.filter((f) => !isMedia(f.info));
  const mediaGroup: ShareGroup = {
    files: media,
    icon: 'image',
    label: (count) => t('receive.saveMedia', { count }),
    againLabel: t('receive.saveMediaAgain'),
  };
  const othersGroup: ShareGroup =
    media.length === 0
      ? {
          files: others,
          icon: 'save',
          label: (count) => t('receive.save', { count }),
          againLabel: t('receive.saveAgain'),
        }
      : {
          files: others,
          icon: 'file',
          label: (count) => t('receive.saveOthers', { count }),
          againLabel: t('receive.saveOthersAgain', { count: others.length }),
        };
  return [mediaGroup, othersGroup].filter((g) => g.files.length > 0);
}
