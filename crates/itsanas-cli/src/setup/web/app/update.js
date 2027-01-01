  // The version ready to install, the update under way or how it ended, at the
  // top of the page (`update` of /api/state); what a version brought
  // (/api/news); and the account's machines in one look (/api/machines). What
  // is said comes in the three languages: the page picks its own.
  function mine(texts) { return texts[document.documentElement.lang] || texts.en; }

  let updateAsked = false;
  function showUpdate(update) {
    // Asked a moment ago: the note of the last one is not this one's answer.
    const working = update.working || updateAsked;
    $('st-update-card').hidden = !(update.ready || update.said || updateAsked);
    if (update.said && !(updateAsked && !update.working)) {
      $('st-update-state').textContent = mine(update.said);
    } else if (updateAsked) {
      $('st-update-state').textContent = t('One moment…');
    } else if (update.ready) {
      $('st-update-state').textContent = t('ITSaNAS {version} is ready. Installing it takes a minute or two, and your files stay where they are.')
        .replace('{version}', update.ready);
    }
    $('st-update-go').hidden = working || update.done || !(update.ready || update.again);
    $('st-update-go').textContent = update.again ? t('Try again') : t('Install it');
    $('st-update-open').hidden = !update.done;
  }

  async function installUpdate() {
    updateAsked = true;
    showUpdate({});
    try {
      await api('POST', '/api/host', { name: 'update' });
      // A phone answers in a window of its own; a computer's note follows.
      if (onPhone) { updateAsked = false; $('st-update-card').hidden = true; return; }
      setTimeout(function () { updateAsked = false; }, 3000);
    } catch (e) {
      updateAsked = false;
      $('st-update-card').hidden = false;
      $('st-update-go').hidden = false;
      $('st-update-state').textContent = e.message;
    }
  }

  // This page is still the version before: the one installed opens its own.
  async function openNewPage() {
    try {
      await api('POST', '/api/host', { name: 'update-open' });
      closePage();
    } catch (e) { $('st-update-state').textContent = e.message; }
  }

  let newsRead = null;
  function drawNews() {
    const list = $('st-news-lines');
    list.textContent = '';
    newsRead.versions.forEach(function (version) {
      mine(version).forEach(function (line) {
        const item = document.createElement('li');
        item.textContent = line;
        list.appendChild(item);
      });
    });
  }
  async function news(asked) {
    try { newsRead = await api('GET', '/api/news'); } catch (e) { return; }
    const some = newsRead.versions.length > 0;
    $('st-news-show').hidden = !some;
    drawNews();
    if (!some || !(newsRead.fresh || asked)) { return; }
    $('st-news-card').hidden = false;
    if (asked) { openAt($('st-news-card'), $('st-h-news')); }
  }
  function newsSeen() {
    $('st-news-card').hidden = true;
    api('POST', '/api/news', {}).catch(function () { /* shown once more */ });
  }

  function machineLine(machine, tending) {
    const item = document.createElement('li');
    item.className = 'machine';
    const title = document.createElement('strong');
    title.textContent = machine.name;
    const when = machine.here ? t('this machine')
      : machine.seen ? t('last heard from {when}').replace('{when}', ago(machine.seen))
        : t('never heard from by this machine');
    const runs = machine.version ? 'ITSaNAS ' + machine.version : (machine.behind ? t('an older ITSaNAS') : '');
    const line = document.createElement('div');
    line.append(title, ' \u00b7 ' + when + (runs ? ' \u00b7 ' + runs : ''));
    item.appendChild(line);
    const note = function (words, warns) {
      const mark = document.createElement('p');
      mark.className = warns ? 'help behind' : 'help';
      mark.textContent = words;
      item.appendChild(mark);
    };
    if (machine.totals) { note(spaceWords(machine.totals)); }
    if (machine.behind) { note(t('Update it when you can.'), true); }
    if (machine.silent) { note(t('Silent for a week or more: switch it on, its copies age.'), true); }
    if (machine.nearlyFull) { note(t('Its disk is nearly full.'), true); }
    if (tending && !machine.here) { tendMachine(item, machine, tending); }
    return item;
  }
  // What a machine, or all of them together, gives and keeps.
  function spaceWords(totals) {
    const words = [t('{size} of your files').replace('{size}', gigabytes(totals.own))];
    if (totals.given || totals.held) {
      words.push(t('{held} held for others of {given} offered').replace('{held}', gigabytes(totals.held)).replace('{given}', gigabytes(totals.given)));
    }
    if (totals.free !== null) { words.push(t('{size} free').replace('{size}', gigabytes(totals.free))); }
    if (totals.alone >= 1e8) { words.push(t('{size} on no other machine yet').replace('{size}', gigabytes(totals.alone))); }
    return words.join(' \u00b7 ');
  }
  function safeWords(copies) {
    if (!copies) { return t('No file of this account is here yet.'); }
    if (copies.have >= copies.want) {
      return t('Your files are safe: {n} complete copies are on other machines.').replace('{n}', copies.have);
    }
    if (copies.have > 0) {
      return t('One complete copy of your files is on another machine; {n} are wanted. Keep your other machines on until it is done.').replace('{n}', copies.want);
    }
    return t('No other machine holds all your files yet. Keep your other machines on, or add one.');
  }
  async function machines() {
    let reply;
    try { reply = await api('GET', '/api/machines'); } catch (e) { $('st-machines-safe').textContent = e.message; return; }
    drawMachines(reply);
  }
  function drawMachines(reply) {
    $('st-tended').checked = reply.tended;
    $('st-machines-safe').textContent = safeWords(reply.copies);
    $('st-machines-together').textContent = reply.together && reply.machines.length > 1
      ? t('Together: {figures}').replace('{figures}', spaceWords(reply.together)) : '';
    const list = $('st-machines');
    list.textContent = '';
    reply.machines.forEach(function (machine) { list.appendChild(machineLine(machine, reply.tending[machine.id])); });
    hearTended(reply);
    const behind = reply.machines.filter(function (machine) { return machine.behind; }).length;
    $('st-machines-behind').hidden = !behind;
    $('st-machines-behind').textContent = behind === 1 ? t('One waits for an update.')
      : t('{n} wait for an update.').replace('{n}', behind);
  }

  function initUpdate(state) {
    $('st-update-go').addEventListener('click', installUpdate);
    $('st-update-open').addEventListener('click', openNewPage);
    $('st-check-update').addEventListener('click', function () {
      installUpdate();
      $('st-update-said').textContent = onPhone ? '' : t('Asked: how it goes is said at the top of this page.');
    });
    $('st-news-ok').addEventListener('click', newsSeen);
    $('st-tended').addEventListener('change', letTend);
    $('st-news-show').addEventListener('click', function () { news(true); });
    $('lang').addEventListener('change', function () { if (newsRead) { drawNews(); } });
    $('st-g-machines').addEventListener('toggle', function () { if ($('st-g-machines').open) { machines(); proof(false); } });
    news(section === 'news');
    // Only from a daemon already at work: a stopped machine is not opened for it.
    if (state.settings.running) { machines(); }
  }
