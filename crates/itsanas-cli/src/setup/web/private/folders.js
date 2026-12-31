  // ----------------------------------------------------- the private folders
  const current = '';
  function buildProgress() { draw(); }
  function markProgress() { /* no steps here */ }

  let folders = [];
  let saves = false;
  // The folder open on the page, where in it, and what it holds.
  let folder = null;
  let at = '';
  let files = [];
  let inTrash = false;
  // The files ticked, each with the folder it was ticked in.
  const chosen = new Map();

  function tell(text) {
    $('told').textContent = text;
    $('told').hidden = !text;
  }

  // Do `what`, and say what went wrong with it.
  async function attempt(what) {
    say('');
    try {
      return await what();
    } catch (error) {
      say(error.message);
      return undefined;
    }
  }

  function call(act, form) { return api('POST', '/api/private' + act, form || {}); }

  function inside(act, form) { return call(act, Object.assign({ id: folder.id }, form || {})); }

  // A job the server started: follow it until it is over; what it says.
  async function follow(act, form) {
    await call(act, form);
    for (;;) {
      await new Promise(function (resolve) { setTimeout(resolve, 500); });
      const state = await api('GET', '/api/state');
      if (state.run.phase === 'running') {
        tell(state.run.waiting ? t('Waiting for:') + ' ' + t(state.run.waiting) : '');
        continue;
      }
      tell('');
      if (state.run.phase === 'failed') { throw new Error(said(state.run.failed.error)); }
      return said(state.run.lines[state.run.lines.length - 1] || '');
    }
  }

  async function reload() {
    const reply = await call('');
    folders = reply.folders;
    saves = reply.saves;
    $('hides-new').checked = reply.hides_new;
    if (folder) {
      const still = folders.find(function (one) { return one.id === folder.id; });
      if (still && still.open) {
        folder = still;
        files = (await inside('/files')).files.map(function (row) {
          return { id: row[0], name: row[1], size: row[2], modified: row[3], here: row[4], trashed: row[5] };
        });
      } else { leave(); }
    }
    draw();
  }

  function leave() {
    folder = null;
    files = [];
    at = '';
    inTrash = false;
    chosen.clear();
    closeViewer();
  }

  function rowOf(name, much, act) {
    const item = document.createElement('li');
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'name';
    button.textContent = name;
    button.addEventListener('click', act);
    const line = document.createElement('span');
    line.className = 'much';
    line.textContent = much;
    item.append(button, line);
    return item;
  }

  function counted(count, bytes) {
    return (count === 1 ? t('1 file') : t('{count} files').replace('{count}', count)) + ' · ' + sized(bytes);
  }

  function drawFolders() {
    const list = $('folders');
    list.replaceChildren();
    const words = searched($('find')).trim().toLowerCase();
    folders.forEach(function (one) {
      const title = one.title || t('A folder whose password is gone');
      if (words && title.toLowerCase().indexOf(words) < 0) { return; }
      const item = rowOf((one.open ? '🔓 ' : '🔒 ') + title, counted(one.files, one.bytes), function () { attempt(function () { return enter(one); }); });
      if (!one.open) {
        const erase = document.createElement('button');
        erase.type = 'button';
        erase.textContent = t('Forgotten password');
        erase.addEventListener('click', function () { attempt(function () { return forgotten(one); }); });
        item.append(erase);
      }
      list.append(item);
    });
    $('none').hidden = folders.length > 0;
  }

  async function enter(one) {
    if (!one.open) {
      if (!one.title) { return forgotten(one); }
      await follow('/open', { id: one.id });
    }
    leave();
    folder = one;
    await reload();
    await offerWaiting();
    return undefined;
  }

  async function forgotten(one) {
    const title = one.title || '';
    const typed = await askText({
      title: t('Delete this private folder?'),
      help: t('Without its password nothing opens it, and nobody can give it back to you. Deleting it deletes all that is in it, on every machine.'),
      label: title ? t('Type its title to delete it') + ' (' + title + ')' : '',
      yes: t('Delete for good'),
      value: '',
    });
    if (typed === null) { return; }
    const words = await follow('/erase', { id: one.id, title: typed });
    await reload();
    tell(words);
  }

  async function destroyOld() {
    const yes = await askText({
      title: t('Destroy the old copies on this machine?'),
      help: t('What a file was before you moved it into a private folder is kept here, given to nobody, in case a machine that was away still needs it. The account opens it without the password of the folder. Destroyed, nothing brings it back. Do it on each of your computers.'),
      yes: t('Destroy'),
      value: '',
    });
    if (yes === null) { return; }
    const freed = (await call('/destroy')).freed;
    tell(freed ? t('Destroyed on this machine:') + ' ' + sized(freed) : t('No old copy is on this machine.'));
  }

  // One field, or a plain yes when it has no label; `null` for no.
  function askText(what) {
    const dialog = $('ask');
    $('ask-title').textContent = what.title;
    $('ask-help').textContent = what.help || '';
    $('ask-label').textContent = what.label || '';
    $('ask-yes').textContent = what.yes;
    $('ask-name').value = what.value;
    $('ask-name').hidden = !what.label;
    return new Promise(function (done) {
      let answer = null;
      $('ask-form').onsubmit = function () { answer = $('ask-name').value.trim(); };
      $('ask-no').onclick = function () { dialog.close(); };
      dialog.onclose = function () { done(answer); };
      dialog.showModal();
      if (what.label) { $('ask-name').focus(); }
    });
  }

  // The title and whether it is hidden, for a new folder or for this one.
  function making(one) {
    const dialog = $('making');
    $('making-title').textContent = one ? t('Change this folder') : t('New private folder');
    $('making-name').value = one ? one.title : '';
    $('making-hidden').checked = one ? one.hidden : $('hides-new').checked;
    $('making-help').hidden = Boolean(one);
    $('making-password').hidden = !one;
    $('making-yes').textContent = one ? t('Save') : t('Create');
    return new Promise(function (done) {
      let answer = null;
      $('making-form').onsubmit = function () {
        answer = { title: $('making-name').value.trim(), hidden: String($('making-hidden').checked) };
      };
      $('making-password').onclick = function () { answer = 'password'; dialog.close(); };
      $('making-no').onclick = function () { dialog.close(); };
      dialog.onclose = function () { done(answer); };
      dialog.showModal();
      $('making-name').focus();
    });
  }

  async function makeOne() {
    const asked = await making(null);
    if (!asked) { return; }
    const words = await follow('/new', asked);
    await reload();
    tell(words);
  }

  async function editOne() {
    const asked = await making(folder);
    if (!asked) { return; }
    const words = asked === 'password' ? await follow('/password', { id: folder.id }) : '';
    if (!words) { await inside('/set', asked); }
    await reload();
    tell(words);
  }
