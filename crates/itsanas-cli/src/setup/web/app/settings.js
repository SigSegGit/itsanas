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
    exposed: [N('Running, but fewer than 2 complete copies of your files are elsewhere right now: your other machines are unreachable or refusing, or there is none yet (itsanas status says which)'), 'bad'],
    short: [N('Running, but this disk no longer has room for what it pledged: lower the pledge'), 'bad'],
    // ARCHITECTURE §7: rounds that reach no other machine for hours, and a
    // vault that refuses the daemon's write probe.
    isolated: [N('Running, but it has not reached any of your other machines for hours: check that this machine is online'), 'bad'],
    unwritable: [N('Running, but this disk refuses every write: what it promised to others fails'), 'bad'],
    failing: [N('Running, but a machine failed a storage check: what it holds no longer counts as a copy'), 'bad'],
    lowdisk: [N('Running, but this disk is nearly full: free some room before writes start to fail'), 'bad'],
    // A machine of the account unheard for over 30 hours (`unseen.rs`, `SILENT_AFTER`).
    unseen: [N('Running, but a machine of your account has not been seen for more than a day: its files since then are not backed up here (itsanas status says which)'), 'bad'],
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

  async function lowerToFit() {
    const gb = $('st-alert-fit').dataset.gb;
    if (!gb || !window.confirm(t(N('Promise {n} GB to the other machines of the account instead? What this machine already keeps for them stays.')).replace('{n}', gb))) { return; }
    $('st-alert-fit').disabled = true;
    try {
      await api('POST', '/api/run', { pledge: gb + 'G' });
      $('st-said').textContent = t('ITSaNAS restarts (a few seconds).');
      $('st-run').hidden = false;
      settingsRun();
    } catch (e) {
      $('st-said').textContent = e.message;
    } finally {
      $('st-alert-fit').disabled = false;
    }
  }

  const initial = {};
  let settingsTimer = null;
  let diskAsked = false;

  function renderSettings(settings) {
    const status = settings.status === 'unknown' && typeof settings.status_age === 'number' ? 'unreadable' : settings.status;
    const word = STATUS_WORDS[status] || STATUS_WORDS.unknown;
    show($('st-status'), word[0]);
    $('st-status').textContent = statusWords(settings, word[0]);
    $('st-dot').className = 'dot ' + word[1];
    renderAlert(settings, status);
    $('pause').hidden = settings.paused;
    $('pause-for').hidden = settings.paused;
    $('resume').hidden = !settings.paused;
    $('st-pledge-now').textContent = t('Now:') + ' ' + settings.pledge;
    $('st-update').hidden = !settings.update_notice;
    $('st-update').textContent = said(settings.update_notice || '');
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
  // takes no second press meanwhile. What it returns puts back what was enabled.
  function busy(line) {
    const card = line.closest('section') || line.parentElement;
    const off = Array.from(card.querySelectorAll('button')).filter(function (b) { return !b.disabled; });
    off.forEach(function (b) { b.disabled = true; });
    line.textContent = t('One moment…');
    return function () {
      off.forEach(function (b) { b.disabled = false; });
      line.textContent = '';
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
    initial.folder = settings.folder || '';
    initial.coordinator = settings.coordinator || '';
    initial.updates = settings.updates || 'notify';
    $('st-updates').value = initial.updates;
    // At once, from the configuration: the machines' list takes longer.
    $('st-places-choice').value = settings.locate;
    choiceLoaded();
    $('st-folder').value = initial.folder;
    $('st-coordinator').value = initial.coordinator;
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
      permissions(state.host);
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
    // stays on screen until Apply.
    if (hostingShown && JSON.stringify(hostingForm()) !== hostingShown) { return; }
    $('st-contribute').checked = values.contribute;
    $('st-floor').value = values.batteryFloor;
    $('st-charging').value = values.chargingMinutes;
    $('st-allowance').value = values.meteredGb;
    $('st-period').value = values.meteredPeriod;
    $('st-contribute-fields').disabled = !values.contribute;
    hostingShown = JSON.stringify(hostingForm());
  }

  function settingsForm() {
    const form = {};
    const pledge = $('st-pledge').value.trim();
    if (pledge !== '') { form.pledge = pledge + 'G'; }
    const folder = $('st-folder').value.trim();
    if (folder && folder !== initial.folder) { form.folder = folder; }
    const coordinator = $('st-coordinator').value.trim();
    if (coordinator && coordinator !== initial.coordinator) { form.coordinator = coordinator; }
    const invite = $('st-invite').value.trim();
    if (invite) { form.invite = invite; }
    if ($('st-updates').value !== initial.updates) { form.updates = $('st-updates').value; }
    return form;
  }

  async function apply() {
    if (JSON.stringify(hostingForm()) !== hostingShown) {
      try {
        await api('POST', '/api/hosting', hostingForm());
        hostingShown = JSON.stringify(hostingForm());
        $('st-said').textContent = t('Saved.');
      } catch (e) {
        $('st-said').textContent = e.message;
        return;
      }
    }
    const form = settingsForm();
    if ($('st-pledge').value.trim() !== '' && !/^\d+$/.test($('st-pledge').value.trim())) {
      $('st-said').textContent = t('Type a whole number of GB.');
      return;
    }
    if (Object.keys(form).length === 0) {
      if (!$('st-said').textContent) { $('st-said').textContent = t('Nothing was changed.'); }
      return;
    }
    $('apply').disabled = true;
    try {
      await api('POST', '/api/run', form);
      $('st-said').textContent = t('ITSaNAS restarts (a few seconds).');
      $('st-run').hidden = false;
      settingsRun();
    } catch (e) {
      $('st-said').textContent = e.message;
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
      $('st-said').textContent = state.settings.running ? t('Saved. ITSaNAS runs again.') : t('Saved.');
      $('st-pledge').value = '';
      $('st-invite').value = '';
      fillSettings(state.settings);
    } else {
      const failed = run.failed || { error: '', remedy: '' };
      $('st-said').textContent = t('Not saved:') + ' ' + failed.error + '\n' + t('What to do:') + ' ' + failed.remedy;
    }
  }

  // A job that asks in a native window (/api/forgot, /api/words, /api/passphrase):
  // started here, followed through /api/state, and never given a secret.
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
      label.textContent = device.short + (device.address ? ' \u00b7 ' + device.address : '') +
        (device.thisPhone ? ' \u00b7 ' + t('this machine') : '') +
        (device.dormant ? ' \u00b7 ' + t('resting, not heard from for over a week') : '') +
        (device.unconfirmed ? ' \u00b7 ' + t('named only by the coordinator; no signed record of it here') : '');
      item.appendChild(label);
      if (!device.thisPhone) {
        const button = document.createElement('button');
        button.type = 'button';
        button.textContent = t('Withdraw');
        button.addEventListener('click', function () { withdrawDevice(device, list, line); });
        item.appendChild(button);
      }
      list.appendChild(item);
    });
    if (!reply.complete && !keepSaid) {
      line.textContent = t('Only some of the devices could be listed: those heard from lately.');
    }
  }

  async function withdrawDevice(device, list, line) {
    if (!window.confirm(t('Withdraw this device? Nothing will dial it again. To use it again it must be set up afresh.') + '\n' + device.short)) { return; }
    const done = busy(line);
    let reply;
    try { reply = await api('POST', '/api/withdraw', { id: device.id }); } catch (e) { done(); line.textContent = e.message; return; }
    done();
    await showDevices(list, line, true);
    line.textContent = said(reply.said);
  }

