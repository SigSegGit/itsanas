  // The account's exact duplicates (/api/duplicates). Read when the section
  // opens; a button puts copies in the account's trash: those of one file
  // (`keep`), or of every photo, film and recording.
  // One request after another: a click marks its row and gives the page back
  // at once, the list is drawn again when nothing waits any more.
  const duplicatesAsked = [];
  let duplicatesStamp = '';
  let duplicatesBusy = false;
  function askDuplicates(item, form) {
    if (item) {
      item.classList.add('leaving');
      item.querySelectorAll('button').forEach(function (button) { button.disabled = true; });
    }
    duplicatesAsked.push(form);
    if (!duplicatesBusy) { duplicates(); }
  }
  async function duplicates() {
    if (duplicatesBusy) { return; }
    const line = $('st-duplicates-said');
    const done = busy(line);
    let reply;
    let total = null;
    duplicatesBusy = true;
    try {
      do {
        const form = duplicatesAsked.shift();
        if (form) { form.stamp = duplicatesStamp; }
        reply = await api(form ? 'POST' : 'GET', '/api/duplicates', form);
        duplicatesStamp = reply.stamp;
        const gone = reply.removed;
        if (gone) {
          total = { copies: gone.copies + (total ? total.copies : 0), bytes: gone.bytes + (total ? total.bytes : 0),
            left: gone.left + (total ? total.left : 0), days: gone.days };
        }
      } while (duplicatesAsked.length);
    } catch (e) {
      // What waited was asked of a list that is no longer the one shown.
      duplicatesAsked.length = 0;
      try { reply = await api('GET', '/api/duplicates'); duplicatesStamp = reply.stamp; showDuplicates(reply, null); } catch (_) { /* said below */ }
      line.textContent = e.message;
      return;
    } finally { duplicatesBusy = false; done(); }
    showDuplicates(reply, total);
  }
  function showDuplicates(reply, gone) {
    const line = $('st-duplicates-said');
    const list = $('st-duplicates-list');
    const media = $('st-duplicates-media');
    const all = $('st-duplicates-everything');
    const every = reply.everything;
    all.hidden = !(every.copies + every.shots);
    all.textContent = t('Do it all: {copies} copies and {shots} shots of bursts, {size}')
      .replace('{copies}', every.copies).replace('{shots}', every.shots).replace('{size}', gigabytes(every.freed));
    all.onclick = function () {
      const asks = t('The file to keep of each group and the largest shot of each burst stay. Everything else leaves in one go.');
      if (window.confirm(asks + '\n\n' + $('st-duplicates-rule').textContent)) { all.disabled = true; askDuplicates(null, { everything: 'true' }); }
    };
    all.disabled = false;
    $('st-duplicates-rule').textContent = reply.hereOnly
      ? t('This machine deletes for itself only: what leaves here stays on the others.')
      : t('What leaves goes to the trash of the account, for every machine, where any of them restores it.');
    media.hidden = !reply.media.copies;
    media.textContent = t('Remove {count} copies of photos, films and recordings: {size}')
      .replace('{count}', reply.media.copies).replace('{size}', gigabytes(reply.media.freed));
    media.onclick = function () {
      if (window.confirm(t('The oldest of each stays.') + ' ' + $('st-duplicates-rule').textContent)) {
        askDuplicates(null, {});
      }
    };
    list.textContent = '';
    reply.groups.forEach(function (group) {
      const item = document.createElement('li');
      item.textContent = [group.keep, gigabytes(group.size)].concat(group.others.map(function (other) {
        return t('copy: {path}').replace('{path}', other);
      })).join(' \u00b7 ');
      const button = document.createElement('button');
      button.type = 'button';
      button.textContent = t('Remove the copies');
      button.onclick = function () { askDuplicates(item, { keep: group.keep, paths: [group.keep].concat(group.others).join('\n') }); };
      item.appendChild(document.createTextNode(' '));
      item.appendChild(button);
      list.appendChild(item);
    });
    const others = $('st-not-taken-list');
    const names = {
      forwarded: t('Received through a messaging application'),
      screenshots: t('Screenshots'),
      downloads: t('Downloads'),
    };
    others.textContent = '';
    (reply.notTaken || []).forEach(function (total) {
      const item = document.createElement('li');
      item.textContent = [names[total.origin] || total.origin,
        t('{count} files').replace('{count}', total.files), gigabytes(total.bytes)].join(' \u00b7 ');
      others.appendChild(item);
    });
    if (!others.childNodes.length) {
      const item = document.createElement('li');
      item.textContent = t('None: every file is from this account.');
      others.appendChild(item);
    }
    const bursts = $('st-bursts-list');
    bursts.textContent = '';
    (reply.bursts || []).forEach(function (burst) {
      const item = document.createElement('li');
      item.textContent = [burst.keep,
        t('{count} shots more').replace('{count}', burst.others.length), gigabytes(burst.freed)].join(' \u00b7 ');
      const button = document.createElement('button');
      button.type = 'button';
      button.textContent = t('Keep this one only');
      button.onclick = function () {
        if (window.confirm(t('The other shots of this burst leave.') + ' ' + $('st-duplicates-rule').textContent)) {
          askDuplicates(item, { burst: burst.keep, paths: [burst.keep].concat(burst.others).join('\n') });
        }
      };
      item.appendChild(document.createTextNode(' '));
      item.appendChild(button);
      bursts.appendChild(item);
    });
    if (!bursts.childNodes.length) {
      const item = document.createElement('li');
      item.textContent = t('No burst of shots.');
      bursts.appendChild(item);
    }
    if (gone) {
      line.textContent = !gone.days ? t('Let go on this machine: {count}, {size}.').replace('{count}', gone.copies).replace('{size}', gigabytes(gone.bytes)) : t('Copies in the trash: {count}, {size}. They leave every machine in {days} days, unless one restores them.')
        .replace('{count}', gone.copies).replace('{size}', gigabytes(gone.bytes)).replace('{days}', gone.days);
      if (gone.left) {
        line.textContent += ' ' + t('Copies left alone: {count}. The file to keep is not on this machine, or the path is too long.').replace('{count}', gone.left);
      }
      return;
    }
    line.textContent = reply.groups.length
      ? t('Removing the copies frees {size} on a machine that holds them all.').replace('{size}', gigabytes(reply.freed))
      : t('No file of this account has the content of another.');
  }
