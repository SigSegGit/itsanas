  // ------------------------------------------------- the files of one folder
  function visible() {
    return files.filter(function (file) { return Boolean(file.trashed) === inTrash; });
  }

  // What lies at `at`: its folders, then its files. The trash is one list.
  function level() {
    const words = searched($('find')).trim().toLowerCase();
    const flat = inTrash || Boolean(words);
    const under = at ? at + '/' : '';
    const made = new Map();
    const here = [];
    visible().forEach(function (file) {
      if (flat) {
        if (file.name.toLowerCase().indexOf(words) >= 0) { here.push(file); }
        return;
      }
      if (file.name.slice(0, under.length) !== under) { return; }
      const rest = file.name.slice(under.length);
      const cut = rest.indexOf('/');
      if (cut < 0) { here.push(file); return; }
      const name = rest.slice(0, cut);
      const known = made.get(name) || { name: name, files: [] };
      known.files.push(file);
      made.set(name, known);
    });
    return { folders: Array.from(made.values()), files: here, flat: flat };
  }

  function tick(ids, name, from) {
    const box = document.createElement('input');
    box.type = 'checkbox';
    box.checked = ids.every(function (id) { return chosen.has(id); });
    box.setAttribute('aria-label', t('Choose') + ' ' + name);
    box.addEventListener('change', function () {
      ids.forEach(function (id) { if (box.checked) { chosen.set(id, from); } else { chosen.delete(id); } });
      drawChosen();
    });
    return box;
  }

  function folderOf(name) { return name.slice(0, Math.max(0, name.lastIndexOf('/'))); }
  function lastOf(name) { return name.slice(name.lastIndexOf('/') + 1); }

  function drawFiles() {
    const there = level();
    const list = $('files');
    list.replaceChildren();
    $('one-title').textContent = folder.title + (at ? ' / ' + at : '');
    there.folders.forEach(function (one) {
      const bytes = one.files.reduce(function (sum, file) { return sum + file.size; }, 0);
      const item = rowOf('📁 ' + one.name, counted(one.files.length, bytes), function () {
        at = at ? at + '/' + one.name : one.name;
        draw();
      });
      item.prepend(tick(one.files.map(function (file) { return file.id; }), one.name, at));
      list.append(item);
    });
    there.files.forEach(function (file) {
      const name = there.flat ? file.name : lastOf(file.name);
      const item = rowOf(name, sized(file.size) + (file.here ? '' : ' · ' + t('not here')), function () { openViewer(file); });
      item.prepend(tick([file.id], name, folderOf(file.name)));
      list.append(item);
    });
    $('empty').hidden = there.folders.length + there.files.length > 0;
    $('trash-help').hidden = !inTrash;
    $('see-trash').setAttribute('aria-pressed', String(inTrash));
    drawChosen();
  }

  function drawChosen() {
    const some = chosen.size > 0;
    $('chosen').hidden = !some;
    $('chosen-count').textContent = t('Chosen:') + ' ' + chosen.size;
    ['do-out', 'do-move', 'do-trash'].forEach(function (id) { $(id).hidden = inTrash; });
    $('do-rename').hidden = inTrash || chosen.size !== 1;
    ['do-restore', 'do-delete'].forEach(function (id) { $(id).hidden = !inTrash; });
  }

  function draw() {
    $('all').hidden = Boolean(folder);
    $('one').hidden = !folder;
    if (folder) { drawFiles(); } else { drawFolders(); $('chosen').hidden = true; }
  }

  // Some files at a time: a request is short, and what is done is done.
  async function onChosen(act, form) {
    const failed = [];
    for (const from of new Set(chosen.values())) {
      const ids = Array.from(chosen.keys()).filter(function (id) { return chosen.get(id) === from; });
      for (let first = 0; first < ids.length; first += 100) {
        const some = ids.slice(first, first + 100).join('\n');
        const reply = await inside(act, Object.assign({ files: some, from: from }, form || {}));
        (reply.failed || []).forEach(function (one) { failed.push(t('Not moved:') + ' ' + one[0] + ' (' + said(one[1]) + ')'); });
      }
    }
    chosen.clear();
    await reload();
    tell(failed.join('\n'));
  }

  async function moveOut() {
    const into = await askText({
      title: t('Move out of the private folder'),
      help: t('They are ordinary files of your account again, which every machine of yours shows.'),
      label: t('Folder of your account to put them in, empty for the top'),
      yes: t('Move out'),
      value: '',
    });
    if (into !== null) { await onChosen('/back', { into: into }); }
  }

  async function moveTo() {
    const into = await askText({
      title: t('Move to a folder'),
      label: t('Folder in this private folder, empty for the top'),
      yes: t('Move'),
      value: at,
    });
    if (into !== null) { await onChosen('/move', { into: into }); }
  }

  async function rename() {
    const file = files.find(function (one) { return chosen.has(one.id); });
    const last = lastOf(file.name);
    const name = await askText({ title: t('Rename'), label: t('New name'), yes: t('Rename'), value: last });
    if (!name || name === last) { return; }
    await onChosen('/rename', { name: file.name.slice(0, file.name.length - last.length) + name });
  }

  async function deleteForGood() {
    const yes = await askText({
      title: t('Delete for good'),
      help: t('They are deleted on every machine, and nothing brings them back.'),
      yes: t('Delete for good'),
      value: '',
    });
    if (yes !== null) { await onChosen('/delete'); }
  }

  // ------------------------------------------------------------- one file seen
  let looked = 0;
  let seen = null;

  function closeViewer() {
    looked++;
    seen = null;
    $('stage').replaceChildren();
    if ($('viewer').open) { $('viewer').close(); }
  }

  function viewerSays(text) {
    $('viewer-said').textContent = text;
    $('viewer-said').hidden = !text;
  }

  async function addressOf(file, mine) {
    for (;;) {
      const reply = await inside('/read', { files: file.id });
      if (reply.url || mine !== looked) { return reply.url; }
      viewerSays(t('It comes from another of your machines…'));
      await new Promise(function (resolve) { setTimeout(resolve, 1000); });
    }
  }

  async function openViewer(file) {
    const mine = ++looked;
    seen = file;
    $('stage').replaceChildren();
    $('viewer-what').textContent = lastOf(file.name);
    $('viewer-save').hidden = !saves;
    viewerSays('');
    if (!$('viewer').open) { $('viewer').showModal(); }
    try {
      const url = await addressOf(file, mine);
      if (mine !== looked) { return; }
      viewerSays('');
      const ending = (/\.([a-z0-9]+)$/i.exec(file.name) || ['', ''])[1].toLowerCase();
      const film = /^(mp4|m4v|mov|webm|mkv|3gp)$/.test(ending);
      if (!film && !/^(jpe?g|png|gif|webp|bmp|avif|hei[cf])$/.test(ending)) {
        viewerSays(saves ? t('This page cannot show this file. Download it to open it.') : t('This page cannot show this file. Move it out to open it.'));
        return;
      }
      const picture = document.createElement(film ? 'video' : 'img');
      picture.addEventListener('error', function () { if (mine === looked) { viewerSays(t('This device cannot show this file.')); } });
      if (film) { picture.controls = true; picture.setAttribute('playsinline', ''); } else { picture.alt = lastOf(file.name); }
      picture.src = url;
      $('stage').replaceChildren(picture);
    } catch (error) {
      if (mine === looked) { viewerSays(error.message); }
    }
  }

  async function save() {
    const file = seen;
    const url = file && await addressOf(file, looked);
    if (!url) { return; }
    const link = document.createElement('a');
    link.href = url + '/save';
    link.download = lastOf(file.name);
    link.click();
  }
