  // What takes the space (/api/sizes), and what is always on this machine
  // (/api/always). Both read when their section opens.
  let sizesAt = '';
  function filesOf(count) {
    return count === 1 ? t('1 file') : t('{count} files').replace('{count}', count);
  }
  async function sizes(folder, gone) {
    const line = $('st-sizes-said');
    const done = busy(line);
    const form = { folder: folder };
    if (gone) { form.path = gone; }
    let reply;
    try {
      reply = await api('POST', '/api/sizes', form);
    } catch (e) { done(); line.textContent = e.message; return; }
    done();
    sizesAt = reply.at;
    showSizes(reply);
    if (reply.removed) {
      line.textContent = reply.removed.days
        ? t('{size} in the trash of the account, for {days} days.').replace('{size}', sized(reply.removed.bytes)).replace('{days}', reply.removed.days)
        : t('{size} let go on this machine alone.').replace('{size}', sized(reply.removed.bytes));
    }
  }
  // One line with its share of the whole, as text and as a bar.
  function sizeRow(name, row, all, open) {
    const item = document.createElement('li');
    if (open) {
      const button = document.createElement('button');
      button.type = 'button';
      button.className = 'link';
      button.textContent = name;
      button.addEventListener('click', open);
      item.appendChild(button);
    } else {
      item.appendChild(document.createTextNode(name));
    }
    item.appendChild(document.createTextNode(' \u00b7 ' + sized(row.bytes) + ' \u00b7 ' + filesOf(row.files) + ' '));
    const bar = document.createElement('meter');
    bar.max = Math.max(all.bytes, 1);
    bar.value = row.bytes;
    bar.setAttribute('aria-hidden', 'true');
    item.appendChild(bar);
    return item;
  }
  function showSizes(reply) {
    const kinds = {
      photos: t('Photos'), videos: t('Videos'), sounds: t('Music and recordings'),
      documents: t('Documents'), archives: t('Archives and installers'), others: t('Everything else'),
    };
    const all = reply.all;
    $('st-sizes-all').textContent = t('{size} in {files}, {here} of it on this machine.')
      .replace('{size}', sized(all.bytes)).replace('{files}', filesOf(all.files)).replace('{here}', sized(all.here));
    $('st-sizes-at').textContent = reply.at || t('The whole account');
    $('st-sizes-up').hidden = !reply.at;
    const list = $('st-sizes-kinds');
    list.textContent = '';
    reply.kinds.forEach(function (row) { list.appendChild(sizeRow(kinds[row.name] || row.name, row, all)); });
    const folders = $('st-sizes-folders');
    folders.textContent = '';
    reply.folders.forEach(function (row) {
      folders.appendChild(sizeRow(row.name.slice(reply.at ? reply.at.length + 1 : 0), row, all, function () { sizes(row.name); }));
    });
    if (reply.more) {
      const item = document.createElement('li');
      item.textContent = t('And {count} smaller folders.').replace('{count}', reply.more);
      folders.appendChild(item);
    }
    $('st-sizes-folders-field').hidden = !reply.folders.length;
    const largest = $('st-sizes-largest');
    largest.textContent = '';
    reply.largest.forEach(function (file) {
      const item = document.createElement('li');
      item.appendChild(document.createTextNode(file.path + ' \u00b7 ' + sized(file.bytes) + ' \u00b7 ' + (file.here ? t('here') : t('not here')) + ' '));
      const away = document.createElement('button');
      away.type = 'button';
      away.textContent = t('Delete');
      away.setAttribute('aria-label', t('Delete') + ' ' + file.path);
      away.addEventListener('click', function () {
        const rule = reply.hereOnly
          ? t('This machine deletes for itself only: what leaves here stays on the others.')
          : t('What leaves goes to the trash of the account, for every machine, where any of them restores it.');
        if (window.confirm(file.path + '\n\n' + rule)) { sizes(sizesAt, file.path); }
      });
      item.appendChild(away);
      largest.appendChild(item);
    });
  }

  async function always(path, off) {
    const line = $('st-always-said');
    const done = busy(line);
    let reply;
    try {
      const form = { path: path };
      if (off) { form.off = 'true'; }
      reply = path ? await api('POST', '/api/always', form) : await api('GET', '/api/always');
    } catch (e) { done(); line.textContent = e.message; return; }
    done();
    if (path && !off) { $('st-always-path').value = ''; }
    const list = $('st-always');
    list.textContent = '';
    reply.always.forEach(function (row) {
      const item = document.createElement('li');
      const parts = [row.path, filesOf(row.files), sized(row.bytes)];
      if (row.missing) { parts.push(t('{count} still to fetch').replace('{count}', row.missing)); }
      item.appendChild(document.createTextNode(parts.join(' \u00b7 ') + ' '));
      const button = document.createElement('button');
      button.type = 'button';
      button.textContent = t('No longer always');
      button.setAttribute('aria-label', t('No longer always') + ' ' + row.path);
      button.addEventListener('click', function () { always(row.path, true); });
      item.appendChild(button);
      list.appendChild(item);
    });
    if (reply.said) {
      line.textContent = off ? t('It follows the limit of this machine again.') : t('It stays on this machine. The next round fetches what is missing.');
    }
  }

