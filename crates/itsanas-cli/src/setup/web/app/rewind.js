  // A folder or the whole account as it was at a time (/api/rewind): a look
  // first, then the change, asked again until nothing is left to do.
  let rewindShown = null;
  function rewindDate() { $('st-rewind-date-field').hidden = $('st-rewind-when').value !== ''; }
  // The machines whose changes can be looked at alone, `by` the one chosen.
  function rewindMachines(machines, by) {
    const list = $('st-rewind-by');
    const any = list.options[0];
    list.replaceChildren(any);
    machines.forEach(function (one) {
      const option = document.createElement('option');
      option.value = one.id;
      option.textContent = one.name;
      list.append(option);
    });
    list.value = by;
    $('st-rewind-by-field').hidden = machines.length < 2 && !by;
  }
  // Shown at `at`, from another section; `only` is the machine to look at alone.
  function rewindTo(at, folder, only) {
    rewindMachines(only ? [only] : [], only ? only.id : '');
    const local = new Date(at * 1000 - new Date(at * 1000).getTimezoneOffset() * 60000);
    $('st-rewind-when').value = '';
    $('st-rewind-date').value = local.toISOString().slice(0, 19);
    $('st-rewind-folder').value = folder;
    rewindDate();
    $('st-g-rewind').open = true;
    $('st-h-rewind').scrollIntoView();
    $('st-h-rewind').focus();
    rewind(false);
  }
  function rewindAsks() {
    const ago = $('st-rewind-when').value;
    const at = ago ? Date.now() / 1000 - Number(ago) : new Date($('st-rewind-date').value).getTime() / 1000;
    return at ? { at: Math.floor(at), folder: $('st-rewind-folder').value.trim(), by: $('st-rewind-by').value } : null;
  }
  async function rewind(go) {
    const line = $('st-rewind-said');
    const asks = go ? rewindShown : rewindAsks();
    if (!asks) { line.textContent = t('Choose a date first.'); return; }
    if (go && !window.confirm(t('Put back as it was, on every machine?'))) { return; }
    const buttons = [$('st-rewind-look'), $('st-rewind-go')];
    buttons.forEach(function (button) { button.disabled = true; });
    const done = busy(line);
    try {
      if (!go) { rewindShown = null; showRewind(asks, await api('POST', '/api/rewind', asks)); return; }
      const form = Object.assign({ go: 'true', added: String($('st-rewind-added').checked) }, asks);
      let back = 0;
      let trashed = 0;
      let reply;
      do {
        reply = await api('POST', '/api/rewind', form);
        back += reply.back;
        trashed += reply.trashed;
        line.textContent = t('Going back… {n} files done.').replace('{n}', back + trashed);
      } while (reply.left && reply.back + reply.trashed);
      hideRewind();
      line.textContent = [t('Files as they were again: {n}.').replace('{n}', back),
        trashed ? t('In the trash: {n}.').replace('{n}', trashed) : '',
        reply.left ? t('Not done: {n}. No machine that answered holds what they were; try again when the others are on.').replace('{n}', reply.left) : ''].join(' ').trim();
    } catch (e) {
      line.textContent = e.message;
    } finally {
      buttons.forEach(function (button) { button.disabled = false; });
      done();
    }
  }
  function hideRewind() {
    $('st-rewind-list').textContent = '';
    ['st-rewind-go', 'st-rewind-added-field'].forEach(function (id) { $(id).hidden = true; });
  }
  function showRewind(asks, reply) {
    hideRewind();
    const list = $('st-rewind-list');
    const names = { edited: t('edited'), deleted: t('deleted'), moved: t('moved here'), added: t('added') };
    reply.files.forEach(function (file) {
      const item = document.createElement('li');
      item.textContent = [file.path, names[file.since], sized(file.size)].join(' \u00b7 ');
      list.appendChild(item);
    });
    const counts = [['edited', '{n} edited'], ['deleted', '{n} deleted'], ['moved', '{n} moved'], ['added', '{n} added']]
      .filter(function (one) { return reply[one[0]]; })
      .map(function (one) { return t(one[1]).replace('{n}', reply[one[0]]); });
    const total = reply.edited + reply.deleted + reply.moved + reply.added;
    if (total > reply.files.length) {
      const item = document.createElement('li');
      item.textContent = t('and {n} more').replace('{n}', total - reply.files.length);
      list.appendChild(item);
    }
    const said = [total ? counts.join(', ') + '.' : t('Nothing changed since: {n} files are as they were.').replace('{n}', reply.had)];
    if (reply.away) { said.push(t('{size} comes from your other machines.').replace('{size}', sized(reply.away))); }
    if (reply.apart.length) {
      said.push(t('Folders shared with another account stay as they are: {names}. Type one above to go back in it.').replace('{names}', reply.apart.join(', ')));
    }
    $('st-rewind-said').textContent = said.join(' ');
    $('st-rewind-added-field').hidden = !reply.added;
    $('st-rewind-go').hidden = !total;
    rewindMachines(reply.machines, asks.by);
    rewindShown = asks;
  }
