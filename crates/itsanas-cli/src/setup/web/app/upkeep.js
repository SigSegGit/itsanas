  // What this phone must allow for ITSaNAS to work with the app closed, one
  // row at a time (Upkeep.kt): Android says whether some are done, and of a
  // maker's own screens only the person can say it.
  const UPKEEP = {
    folder: N('No folder of this phone is sent yet. Choose one, such as Camera: its new files then go to your account by themselves.'),
    unread: N('A folder could not be read the last time. Stop it in the list of folders, then choose it again.'),
    unlock: N('Unlocked by fingerprint alone, the account stays locked once the phone closes ITSaNAS: nothing is sent until you open it again. To let it work by itself, turn the fingerprint off above, then type the passphrase once.'),
    battery: N('Let ITSaNAS work without the battery limits. The phone asks you to confirm.'),
    restricted: N('The phone’s battery setting for ITSaNAS is Restricted, so nothing runs with the app closed. In the app’s battery settings, choose Unrestricted.'),
    bucket: N('Android lets ITSaNAS run only rarely with the app closed, since it was seldom opened. Let it work without the battery limits, and open it now and then.'),
    autostart: N('Turn on Autostart for ITSaNAS, in the phone’s settings, under Apps. On a Huawei or an Honor: App launch, managed by hand, with its three switches on.'),
    maker: N('In the phone’s battery settings, put ITSaNAS among the apps without restriction. On a Samsung: Background usage limits, Never sleeping apps.'),
    unused: N('Turn off “Pause app activity if unused” for ITSaNAS.'),
    recents: N('Open the recent apps, hold the ITSaNAS card and lock it, so that clearing them all leaves it.'),
  };
  function upkeep(host) {
    const known = host.upkeep ? JSON.parse(host.upkeep) : null;
    $('st-upkeep').hidden = !known;
    if (!known) { return; }
    const left = known.rows.filter(function (row) { return row.state !== 'on' && UPKEEP[row.id]; });
    const next = left[0];
    $('st-upkeep-count').textContent = next
      ? t('{done} of {all} done. Next:').replace('{done}', known.rows.length - left.length).replace('{all}', known.rows.length)
      : t('Everything this phone asks for is allowed.');
    $('st-upkeep-next').textContent = next ? t(UPKEEP[next.id]) : '';
    $('st-upkeep-go').hidden = !next || !next.go;
    $('st-upkeep-done').hidden = !next || next.state !== 'unknown';
    $('st-upkeep').dataset.row = next ? next.id : '';
    const passes = known.passes;
    $('st-upkeep-passes').textContent = !passes.last
      ? t('It has not worked in the background yet.')
      : t('In the background in the last 24 hours: {count} times, the last {when}.')
        .replace('{count}', passes.day).replace('{when}', ago(passes.last)) + ' ' +
        (passes.reached ? t('Another of your machines was last reached {when}.').replace('{when}', ago(passes.reached)) : t('None of your other machines was reached yet.'));
  }
  function upkeepButtons() {
    [['st-upkeep-go', 'upkeep'], ['st-upkeep-done', 'upkeep-done']].forEach(function (pair) {
      $(pair[0]).addEventListener('click', function () {
        const row = $('st-upkeep').dataset.row;
        folderSetting(row === 'folder' ? 'folder-add' : pair[1], row === 'folder' ? '' : row);
      });
    });
    // Back from the phone's own settings: what was allowed there shows at once,
    // and a second look for a phone that writes it late.
    document.addEventListener('visibilitychange', function () {
      if (document.hidden || $('st-upkeep').hidden) { return; }
      refreshSettings();
      setTimeout(refreshSettings, 1200);
    });
  }

