  // ------------------------------------------------------------- settings

  const STATUS_WORDS = {
    healthy: [N('Running and up to date'), 'ok'],
    paused: [N('Paused: your files wait until you resume'), ''],
    // Back from a long silence: copies are being proved again, not lost.
    'catching-up': [N('Back after a long silence: catching up with your other machines'), ''],
    // A copied key image in use on two disks: this one writes nothing.
    twin: [N('Another disk holds this machine’s identity: it writes nothing until one of the two is set up afresh'), 'bad'],
    // Each bad word says what was detected and what to do about it.
    stale: [N('Running, but its status has not been updated for {n} min: restart it if this lasts'), 'bad'],
    // MVP.md test L: the daemon runs, the person's files are not elsewhere yet.
    exposed: [N('Running, but fewer than 2 complete copies of your files are elsewhere right now: your other machines are unreachable or refusing, or there is none yet: My machines, below, says which'), 'bad'],
    short: [N('Running, but this disk no longer has room for what it pledged: lower the pledge'), 'bad'],
    // ARCHITECTURE §7: rounds that reach no other machine for hours, and a
    // vault that refuses the daemon's write probe.
    isolated: [N('Running, but it has not reached any of your other machines for hours: check that this machine is online'), 'bad'],
    held: [N('Many files changed at once: waiting for your answer'), 'bad'],
    unwritable: [N('Running, but this disk refuses every write: what it promised to others fails'), 'bad'],
    failing: [N('Running, but a machine failed a storage check: what it holds no longer counts as a copy'), 'bad'],
    lowdisk: [N('Running, but this disk is nearly full: free some room before writes start to fail'), 'bad'],
    // A machine of the account unheard for over 30 hours (`unseen.rs`, `SILENT_AFTER`).
    unseen: [N('Running, but a machine of your account has not been seen for more than a day: its files since then are not backed up here: My machines, below, says which'), 'bad'],
    stopped: [N('Not running'), 'bad'],
    departed: [N('This machine has left the network'), 'bad'],
    unknown: [N('No status yet: the service has not written one'), ''],
    // "unknown" with an age: the status is there, the control file is not read.
    unreadable: [N('Running, but its control file cannot be read: it keeps what it last understood'), 'bad'],
  };
  // The word with what it measured: the minutes of a stale status, and the
  // other nodes of this machine, which share a disk's room.
  function statusWords(settings, english) {
    let text = t(english).replace('{n}', Math.max(1, Math.round((settings.status_age || 0) / 60)));
    if (settings.status === 'short' && settings.several_homes) {
      text += ' ' + t(N('The other instances on this machine share this room if they are on the same disk.'));
    }
    return text;
  }
  // At the top of the page while a promise to others is broken, with what to
  // do: the status word alone went unseen (field report 2026-12-06).
  const ALERTS = {
    short: N('This disk no longer has room for what this machine promised to the other machines of the account. It takes no new data for them until there is room. Free some room on this disk, or lower the pledge to what fits.'),
    unwritable: N('This disk refuses every write: what this machine keeps for others fails. Check the disk: full, read-only after errors, or a loose cable. itsanas status says why.'),
    lowdisk: N('This disk is nearly full: the writes of this machine fail next. Free some room on it.'),
  };

  function renderAlert(settings, status) {
    const alert = ALERTS[status];
    $('st-alert').hidden = !alert;
    if (!alert) { return; }
    $('st-alert-text').textContent = t(alert);
    const fits = status === 'short' && typeof settings.pledge_fits_gb === 'number';
    $('st-alert-fit').hidden = !fits;
    if (fits) {
      $('st-alert-fit').dataset.gb = settings.pledge_fits_gb;
      $('st-alert-fit').textContent = t(N('Lower the pledge to {n} GB')).replace('{n}', settings.pledge_fits_gb);
    }
  }

  // What is on this machine alone, and the wait at the present pace.
  function renderLeft(left) {
    $('st-left').hidden = !left;
    if (!left) { return; }
    const minutes = Math.max(1, Math.ceil((left[1] || 0) / 60));
    const [words, count] = left[1] === null ? [N('Still to send to another machine: {size}'), 0]
      : minutes < 90 ? [N('Still to send to another machine: {size}, about {n} min at the present pace'), minutes]
        : minutes < 2880 ? [N('Still to send to another machine: {size}, about {n} h at the present pace'), Math.round(minutes / 60)]
          : [N('Still to send to another machine: {size}, about {n} days at the present pace'), Math.round(minutes / 1440)];
    $('st-left').textContent = t(words).replace('{size}', sized(left[0])).replace('{n}', count);
  }

  // Many files of the folder changed at once: held until a person answers.
  function renderHeld(held, undoing) {
    $('st-held').hidden = !held && !undoing;
    $('st-held-asks').hidden = !held;
    if (!held) {
      $('st-held-some').textContent = '';
      $('st-held-text').textContent = t(N('Files still to be put back as they were: {n}. No machine that answers holds what they were; this is tried again by itself.'))
        .replace('{n}', undoing);
      return;
    }
    const gone = held.rewritten === 0;
    $('st-held-only').hidden = !gone;
    $('st-held-stop').hidden = gone;
    $('st-held-apply').textContent = t(gone ? N('Delete them from every machine') : N('I changed them: go on'));
    $('st-held-text').textContent = gone
      ? t(N('{m} files are gone from the synced folder, too many at once to be sure it was meant. Your account still has them: nothing is deleted until you answer.')).replace('{m}', held.gone)
      : t(N('Many files of the synced folder changed at once: {n} rewritten, {m} gone. This is what a program that encrypts files looks like, so nothing more is sent to your other machines until you answer.'))
      .replace('{n}', held.rewritten).replace('{m}', held.gone);
    $('st-held-some').textContent = '';
    held.some.forEach(function (path) {
      const item = document.createElement('li');
      item.textContent = path;
      $('st-held-some').appendChild(item);
    });
  }

  // Another machine changed many files: they are here, and can be undone.
  function renderRush(rush) {
    $('st-rush').hidden = !rush;
    if (!rush) { return; }
    $('st-rush-text').textContent = t('{name} edited or deleted {n} files of the account since {when}. If nobody did this on purpose, a program there is damaging them, or somebody else holds it.')
      .replace('{n}', rush.count)
      .replace('{when}', new Date(rush.since * 1000).toLocaleString(document.documentElement.lang || 'en', { dateStyle: 'medium', timeStyle: 'short' }))
      .replace('{name}', function () { return rush.name; });
    $('st-rush-undo').onclick = function () { rewindTo(rush.since, '', { id: rush.by, name: rush.name }); };
    $('st-rush-meant').onclick = function () { rushMeant(rush.by); };
  }
  async function rushMeant(by) {
    try {
      await api('POST', '/api/held', { answer: 'meant', by: by });
      $('st-rush').hidden = true;
      $('st-said').textContent = t('Noted: these changes stay.');
    } catch (e) {
      $('st-said').textContent = e.message;
    }
  }

  async function answerHeld(answer) {
    const asked = answer === 'only-here'
      ? N('Keep these files in the account and off this computer? For each one a sealed copy stays here until your other machines have proved they hold it.')
      : answer === 'delete-gone' ? N('Delete these files from every machine of the account?')
      : answer === 'undo' ? N('Put these files back as they were, on every machine? What they are now stays a version of each.')
      : N('Send these changes to your other machines?');
    if (!window.confirm(t(asked))) { return; }
    try {
      await api('POST', '/api/held', { answer: answer });
      $('st-said').textContent = t(answer === 'undo' ? N('The files are being put back.')
        : answer === 'only-here' ? N('They stay in your account, and out of this folder.') : N('The changes go on.'));
      refreshSettings();
    } catch (e) {
      $('st-said').textContent = e.message;
      refreshSettings();
    }
  }

  async function lowerToFit() {
    const gb = $('st-alert-fit').dataset.gb;
    if (!gb || !window.confirm(t(N('Promise {n} GB to the other machines of the account instead? What this machine already keeps for them stays.')).replace('{n}', gb))) { return; }
    $('st-alert-fit').disabled = true;
    try {
      await api('POST', '/api/hosting', { pledgeGb: gb });
      $('st-said').textContent = t('Saved.');
      refreshSettings();
    } catch (e) {
      $('st-said').textContent = e.message;
    } finally {
      $('st-alert-fit').disabled = false;
    }
  }

  // A field shows what this machine says until somebody changes it, and what
  // they typed stays until it is saved: this runs every two seconds.
  const shown = {};
  function follow(id, value) {
    const field = $(id);
    if (shown[id] !== undefined && field.value !== shown[id]) { return; }
    if (field.value !== value) { field.value = value; }
    shown[id] = field.value;
  }
  function changed(id) { return $(id).value.trim() !== (shown[id] || ''); }
  function wholeNumber(text) { return /^\d+$/.test(text); }

  // One Save button: it sends what its fields say, says what came of it, and
  // the service goes on running meanwhile (/api/hosting, /api/keep, /api/machine).
  async function save(id, route, form, after) {
    const line = $(id + '-said');
    const done = working(line, [$(id + '-save')]);
    let text;
    try {
      const reply = await api('POST', route, form);
      after();
      text = t('Saved.') + (reply.said ? ' ' + said(reply.said) : '');
    } catch (e) { text = said(e.message); }
    done();
    line.textContent = text;
    refreshSettings();
  }

  function saveField(id, route, key) {
    if (!changed(id)) { $(id + '-said').textContent = t('Nothing was changed.'); return; }
    const value = $(id).value.trim();
    save(id, route, { [key]: value }, function () { shown[id] = $(id).value; });
  }

  function saveKeep() {
    const gb = $('st-keep').value.trim();
    // A number field holds nothing when what was typed is no number.
    if ($('st-keep').validity.badInput || (gb !== '' && !wholeNumber(gb))) {
      $('st-keep-said').textContent = t('Type a whole number of GB.');
      return;
    }
    saveField('st-keep', '/api/keep', 'gb');
  }

  function saveContribute() {
    const form = hostingForm();
    if (changed('st-pledge')) {
      form.pledgeGb = $('st-pledge').value.trim();
      if (!wholeNumber(form.pledgeGb)) { $('st-contribute-said').textContent = t('Type a whole number of GB.'); return; }
    } else if (JSON.stringify(form) === hostingShown) {
      $('st-contribute-said').textContent = t('Nothing was changed.');
      return;
    }
    save('st-contribute', '/api/hosting', form, function () {
      hostingShown = JSON.stringify(hostingForm());
      shown['st-pledge'] = $('st-pledge').value;
    });
  }

  let settingsTimer = null;
  let diskAsked = false;

  function renderSettings(settings) {
    const status = settings.status === 'unknown' && typeof settings.status_age === 'number' ? 'unreadable' : settings.status;
    const word = STATUS_WORDS[status] || STATUS_WORDS.unknown;
    show($('st-status'), word[0]);
    $('st-status').textContent = statusWords(settings, word[0]);
    $('st-dot').className = 'dot ' + word[1];
    renderAlert(settings, status);
    renderLeft(settings.left);
    renderHeld(settings.held, settings.undoing);
    renderRush(settings.rush);
    showUsage(settings.usage);
    $('pause').hidden = settings.paused;
    $('pause-for').hidden = settings.paused;
    $('resume').hidden = !settings.paused;
    $('st-pledge-now').textContent = t('Now:') + ' ' + settings.pledge;
    follow('st-pledge', String(settings.pledge_gb));
    follow('st-keep', settings.keep_gb === null ? '' : String(settings.keep_gb));
    follow('st-folder', settings.folder || '');
    follow('st-coordinator', settings.coordinator || '');
    follow('st-updates', settings.updates || 'notify');
    showUpdate(settings.update);
    if (settings.vault) { delete $('st-vault').dataset.en; $('st-vault').textContent = settings.vault; }
    else { show($('st-vault'), N('the default place, next to the data of this machine')); }
    // An old result (yesterday's failure, a terminal's job) is not this
    // page's answer: after "asked" it replaced it at once (2026-12-02).
    if (settings.job && (diskAsked || settings.job.state === 'running')) {
      $('disk-said').textContent = (settings.job.state === 'failed' ? t('Failed:') + ' ' : '') + said(settings.job.said);
      document.querySelectorAll('[data-disk]').forEach(function (b) { b.disabled = settings.job.state === 'running'; });
    }
  }

  // Said while a request runs, with the time it has taken: a portable copy
  // downloads every system's program inside its request, and after the
  // confirmation the page showed nothing for a minute (2026-12-02).
  function elapsed(since) {
    const s = Math.floor((Date.now() - since) / 1000);
    return Math.floor(s / 60) + ':' + String(s % 60).padStart(2, '0');
  }

  function working(out, buttons) {
    const started = Date.now();
    buttons.forEach(function (b) { b.disabled = true; });
    const tick = function () {
      out.textContent = t('Working, do not close this page…') + ' ' + elapsed(started);
    };
    tick();
    const timer = setInterval(tick, 1000);
    return function () { clearInterval(timer); buttons.forEach(function (b) { b.disabled = false; }); };
  }

  // A request that may take a while: said at once on its own line, and its card
  // takes no second press meanwhile. What it returns puts back what was enabled,
  // and leaves what was written since: some write the answer before they are done.
  function busy(line) {
    const card = line.closest('section') || line.parentElement;
    const off = Array.from(card.querySelectorAll('button')).filter(function (b) { return !b.disabled; });
    off.forEach(function (b) { b.disabled = true; });
    const wait = t('One moment…');
    line.textContent = wait;
    return function () {
      off.forEach(function (b) { b.disabled = false; });
      if (line.textContent === wait) { line.textContent = ''; }
    };
  }

  async function disk(form, sure) {
    if (form.path === '') { $('disk-said').textContent = t('Choose a folder first.'); return; }
    if (sure && !window.confirm(t(sure))) { return; }
    const done = working($('disk-said'), Array.from(document.querySelectorAll('[data-disk]')));
    let text;
    try {
      const reply = await api('POST', '/api/disk', form);
      text = said(reply.said);
      diskAsked = form.action.indexOf('portable') !== 0;
    } catch (e) {
      text = e.message;
    }
    done();
    $('disk-said').textContent = text;
    refreshSettings();
  }

  function fillSettings(settings) {
    // At once, from the configuration: the machines' list takes longer.
    $('st-places-choice').value = settings.locate;
    choiceLoaded();
    showPace(settings.pace);
  }

  // How often this machine syncs (`itsanas interval`): one slider over the
  // steps the server sends, slowest first; 30 s and live come only with
  // application mode. A pace that is not a step stays said until moved.
  let paceSteps = [];
  function showPaceValue() {
    const step = paceSteps[Number($('st-pace-slider').value)];
    $('st-pace-value').textContent = step ? t(step.words) : '';
  }
  function showPace(pace) {
    paceSteps = pace.steps || [];
    $('st-pace-slider').max = String(Math.max(paceSteps.length - 1, 0));
    const at = paceSteps.findIndex(function (step) { return step.every === pace.at; });
    $('st-pace-slider').value = String(Math.max(at, 0));
    showPaceValue();
    if (at < 0) { $('st-pace-value').textContent = t('every') + ' ' + pace.at_words + ' ' + t('(now)'); }
  }
  function savePace() {
    const step = paceSteps[Number($('st-pace-slider').value)];
    if (step) { control({ action: 'interval', every: step.every }); }
  }

  // The folders a phone sends, as its app last named them. Drawn again only
  // when they change: this runs every two seconds, over a button being pressed.
  let foldersShown = null;

  function phoneFolders(host) {
    if (host.folders === foldersShown) { return; }
    foldersShown = host.folders;
    const folders = JSON.parse(host.folders || '[]');
    const list = $('st-phone-folders');
    list.textContent = '';
    $('st-phone-folders-none').hidden = folders.length > 0;
    folders.forEach(function (folder) {
      const item = document.createElement('li');
      const label = document.createElement('span');
      label.textContent = folder.name + (folder.unread ? ' — ' + t('not read whole the last time') : '');
      item.appendChild(label);
      const button = document.createElement('button');
      button.type = 'button';
      button.textContent = t('Stop');
      button.setAttribute('aria-label', t('Stop') + ' ' + folder.name);
      button.addEventListener('click', function () { folderSetting('folder-stop', folder.id); });
      item.appendChild(button);
      list.appendChild(item);
    });
  }

  // The folders of the phone's library that are not sent yet, as its app
  // counted them; drawn again only when that changes, like the list above.
  let mediaShown = null;

  function phoneMedia(host) {
    if (host.media === mediaShown) { return; }
    mediaShown = host.media;
    const media = JSON.parse(host.media || '{"folders":[]}');
    const list = $('st-media-list');
    list.textContent = '';
    $('st-media').hidden = !media.ask && !media.folders.length;
    $('st-media-ask').hidden = !media.ask;
    $('st-media-over').hidden = !media.over;
    if (media.over) {
      $('st-media-over').textContent = t('Your own folders hold {total}, and the account has room for {room}. Offer more space, on this phone or another of your machines, to keep them all.')
        .replace('{total}', gigabytes(media.over.bytes)).replace('{room}', gigabytes(media.over.room));
    }
    const names = {
      forwarded: t('Received through a messaging application'),
      screenshots: t('Screenshots'),
      downloads: t('Downloads'),
    };
    media.folders.forEach(function (folder) {
      const item = document.createElement('li');
      const label = document.createElement('span');
      const words = [folder.name];
      if (folder.files) {
        words.push(filesOf(folder.files), folder.bytes < 1e9 ? Math.ceil(folder.bytes / 1e6) + ' ' + t('MB') : gigabytes(folder.bytes));
      }
      if (folder.origin) { words.push(names[folder.origin] || folder.origin); }
      label.textContent = words.join(' \u00b7 ') + ' ';
      item.appendChild(label);
      const button = document.createElement('button');
      button.type = 'button';
      button.textContent = t('Add');
      button.setAttribute('aria-label', t('Add') + ' ' + folder.name);
      button.addEventListener('click', function () { folderSetting('folder-add', folder.id); });
      item.appendChild(button);
      list.appendChild(item);
    });
  }

  async function folderSetting(name, value) {
    try {
      await api('POST', '/api/host', { name: name, value: value });
    } catch (e) { say(e.message); return; }
    refreshSettings();
  }

  async function refreshSettings() {
    try {
      const state = await api('GET', '/api/state');
      renderSettings(state.settings);
      phoneFolders(state.host);
      phoneMedia(state.host);
      permissions(state.host);
      upkeep(state.host);
      roll(state.host);
      await renderHosting();
      return state;
    } catch (e) {
      say(e.message);
      return null;
    }
  }

  async function control(form) {
    try {
      const reply = await api('POST', '/api/control', form);
      $('st-said').textContent = said(reply.said);
    } catch (e) {
      $('st-said').textContent = e.message;
    }
    refreshSettings();
  }

  // What the switch's section showed last, to send only a change.
  let hostingShown = '';

  function hostingForm() {
    return {
      contribute: $('st-contribute').checked ? 'on' : 'off',
      batteryFloor: $('st-floor').value.trim(),
      chargingMinutes: $('st-charging').value.trim(),
      meteredGb: $('st-allowance').value.trim(),
      meteredPeriod: $('st-period').value,
    };
  }

  async function renderHosting() {
    if (!hostingOffered) { return; }
    const values = await api('GET', '/api/hosting');
    // This runs every two seconds, and somebody may be typing: what they changed
    // stays on screen until Save.
    if (hostingShown && JSON.stringify(hostingForm()) !== hostingShown) { return; }
    $('st-contribute').checked = values.contribute;
    $('st-floor').value = values.batteryFloor;
    $('st-charging').value = values.chargingMinutes;
    $('st-allowance').value = values.meteredGb;
    $('st-period').value = values.meteredPeriod;
    $('st-contribute-fields').disabled = !values.contribute;
    hostingShown = JSON.stringify(hostingForm());
  }

  // The coordinator and an invitation register the account: the setup engine's
  // work, which asks for the passphrase in its own window when it needs it.
  async function apply() {
    const line = $('st-connect-said');
    const form = {};
    if (changed('st-coordinator') && $('st-coordinator').value.trim()) { form.coordinator = $('st-coordinator').value.trim(); }
    if ($('st-invite').value.trim()) { form.invite = $('st-invite').value.trim(); }
    if (Object.keys(form).length === 0) { line.textContent = t('Nothing was changed.'); return; }
    $('apply').disabled = true;
    try {
      await api('POST', '/api/run', form);
      line.textContent = t('ITSaNAS restarts (a few seconds).');
      $('st-run').hidden = false;
      settingsRun();
    } catch (e) {
      line.textContent = e.message;
      $('apply').disabled = false;
    }
  }

  async function settingsRun() {
    const state = await refreshSettings();
    if (!state) { $('apply').disabled = false; return; }
    const run = state.run;
    renderWindow($('st-window-notice'), null, run.waiting);
    document.querySelectorAll('#st-run [data-secret-warning]').forEach(function (w) { w.hidden = !run.waiting; });
    if (run.step) {
      const page = pageOfEngine(run.step);
      $('st-run-step').textContent = t('Now:') + ' ' + t(STEPS.find(function (s) { return s.page === page; }).label);
    }
    if (run.phase === 'running') {
      setTimeout(settingsRun, 1000);
      return;
    }
    $('apply').disabled = false;
    $('st-run-step').textContent = '';
    if (run.phase === 'done') {
      $('st-connect-said').textContent = state.settings.running ? t('Saved. ITSaNAS runs again.') : t('Saved.');
      $('st-invite').value = '';
      delete shown['st-coordinator'];
      fillSettings(state.settings);
    } else {
      const failed = run.failed || { error: '', remedy: '' };
      $('st-connect-said').textContent = t('Not saved:') + ' ' + failed.error + '\n' + t('What to do:') + ' ' + failed.remedy;
    }
  }

  // A job that asks in a native window (/api/forgot, /api/words, /api/passphrase):
  // started here, followed through /api/state, and never given a secret.
  const FORGOTTEN = [
    N('The keys on this machine are replaced, under the new passphrase. The account is the same:'),
    N('Files that were only on this machine and are still in the account:'),
    N('Files that could not be brought over yet, tried again each time ITSaNAS starts:'),
    N('What the old keys kept here could not be read: files that were only on this machine may be missing.'),
    N('The old data is kept in:'),
    N('The old device is still on the account\'s list: it leaves it once the network is reached.'),
  ];
  void FORGOTTEN;
  async function forgot() {
    if (!window.confirm(t('Replace the keys on this machine with your 24 recovery words? A window asks for them, then for a new passphrase.'))) { return; }
    await windowJob('/api/forgot', 'st-forgot', 'A window asks for your 24 words, then a new passphrase.');
  }

  async function windowJob(route, buttonId, startedText) {
    const line = $(buttonId + '-said');
    $(buttonId).disabled = true;
    try {
      await api('POST', route);
    } catch (e) {
      $(buttonId).disabled = false;
      line.textContent = said(e.message);
      return;
    }
    line.textContent = t(startedText) + ' ' + t('If you cannot see it, look for ITSaNAS in your taskbar / Dock.');
    for (;;) {
      await new Promise(function (resolve) { setTimeout(resolve, 1000); });
      const state = await refreshSettings();
      if (!state || state.run.phase === 'running') { continue; }
      $(buttonId).disabled = false;
      if (state.run.phase === 'done') {
        line.textContent = said(state.run.lines[state.run.lines.length - 1] || '');
      } else {
        const failed = state.run.failed || { error: '', remedy: '' };
        line.textContent = t('Not changed:') + ' ' + said(failed.error) + '\n' + t('What to do:') + ' ' + said(failed.remedy);
      }
      return;
    }
  }

  // ------------------------------------------------ devices of the account
  //
  // The list is the coordinator's (/api/devices); Withdraw sends the full id the
  // list gave (/api/withdraw), never this machine's own. The same list opens
  // under a setup that stopped at the device limit.
  async function showDevices(list, line, keepSaid) {
    const done = busy(line);
    let reply;
    try { reply = await api('GET', '/api/devices'); } catch (e) { done(); line.textContent = e.message; return; }
    done();
    list.textContent = '';
    reply.devices.forEach(function (device) {
      const item = document.createElement('li');
      const label = document.createElement('span');
      label.textContent = (device.name ? device.name + ' \u00b7 ' : '') + device.short + (device.address ? ' \u00b7 ' + device.address : '') +
        (device.thisPhone ? ' \u00b7 ' + t('this machine') : '') +
        (device.dormant ? ' \u00b7 ' + t('resting, not heard from for over a week') : '') +
        (device.unconfirmed ? ' \u00b7 ' + t('named only by the coordinator; no signed record of it here') : '');
      item.appendChild(label);
      if (!device.thisPhone) {
        const button = document.createElement('button');
        button.type = 'button';
        button.textContent = t('Disconnect');
        button.addEventListener('click', function () { withdrawDevice(device, line, function () { return showDevices(list, line, true); }); });
        item.appendChild(button);
      }
      list.appendChild(item);
    });
    if (!reply.complete && !keepSaid) {
      line.textContent = t('Only some of the devices could be listed: those heard from lately.');
    }
  }

  async function withdrawDevice(device, line, again) {
    if (!window.confirm((device.name ? device.name + ' \u00b7 ' : '') + device.short + '\n\n' + t('Disconnect this machine from the account? It stops syncing with the others for good, and keeps the files already on it. To use it again it must be set up afresh.'))) { return; }
    const done = busy(line);
    let reply;
    try { reply = await api('POST', '/api/withdraw', { id: device.id }); } catch (e) { done(); line.textContent = e.message; return; }
    done();
    await again();
    line.textContent = said(reply.said);
  }

