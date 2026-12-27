
  // Which machine holds what, for whom (/api/holdings). Read when the section
  // opens, never on a timer: it walks what this machine holds.
  function gigabytes(bytes) { return decimals(bytes / 1e9, 1) + ' ' + t('GB'); }
  function holdingLine(words) {
    const item = document.createElement('li');
    item.textContent = words.join(' \u00b7 ');
    return item;
  }
  function machineWords(machine) {
    const words = [machine.name || machine.device, machine.thisMachine ? t('this machine')
      : machine.sameAccount ? t('your machine') : t('a machine of another account')];
    words.push(t('{count} chunks of this account').replace('{count}', machine.chunks));
    if (!machine.thisMachine) {
      if (machine.counted) { words.push(t('counted')); }
      else if (machine.lastSeen) {
        words.push(t('not counted, last heard {when}').replace('{when}', new Date(machine.lastSeen * 1000).toLocaleString()));
      } else { words.push(t('not counted')); }
    }
    if (typeof machine.onPerMille === 'number') {
      words.push(t('on {percent} % of the last {days} days').replace('{percent}', decimals(machine.onPerMille / 10, 1)).replace('{days}', machine.onDays));
    }
    if (machine.pledged !== null && machine.pledged !== undefined) {
      words.push(t('pledges {size}').replace('{size}', gigabytes(machine.pledged)));
    }
    return words;
  }
  function showHoldings(reply) {
    const here = $('st-holdings-here');
    here.textContent = '';
    const line = [reply.hosting
      ? t('{held} held of {pledged} pledged').replace('{held}', gigabytes(reply.held)).replace('{pledged}', gigabytes(reply.pledged))
      : t('Hosting is off: {held} held').replace('{held}', gigabytes(reply.held))];
    if (reply.hosting) {
      line.push(reply.accountsHosted === 1 ? t('for one other account')
        : t('for {count} other accounts').replace('{count}', reply.accountsHosted));
    }
    here.appendChild(holdingLine(line));
    reply.accounts.forEach(function (account) {
      here.appendChild(holdingLine([account.account, gigabytes(account.bytes),
        account.thisAccount ? t('this account') : t('another account')]));
    });
    const disk = $('st-holdings-disk');
    disk.textContent = '';
    reply.sameDisk.forEach(function (other) {
      disk.appendChild(holdingLine([other.name, t('{held} held of {pledged} pledged')
        .replace('{held}', gigabytes(other.held)).replace('{pledged}', gigabytes(other.pledged))]));
    });
    reply.sameDiskStale.forEach(function (name) {
      disk.appendChild(holdingLine([name, t('left out, not updated for a week')]));
    });
    $('st-holdings-disk-block').hidden = !disk.children.length;
    const machines = $('st-holdings-machines');
    machines.textContent = '';
    reply.machines.forEach(function (machine) { machines.appendChild(holdingLine(machineWords(machine))); });
    $('st-holdings-said').textContent = reply.listedAt ? ''
      : t('The pledges of the machines of this account appear after a round reaches the coordinator.');
  }
  async function holdings() {
    const line = $('st-holdings-said');
    const done = busy(line);
    let reply;
    try { reply = await api('GET', '/api/holdings'); } catch (e) { done(); line.textContent = e.message; return; }
    done();
    showHoldings(reply);
  }

  // Under the level asked of the hosts (Copies of your files): how many of the
  // machines that keep copies do it, for the level on screen before it is saved.
  let keepers = [];
  function showLevelMet() {
    const asked = parseFloat($('st-copies-hosts').value) * 10;
    const known = keepers.filter(function (machine) { return typeof machine.onPerMille === 'number'; });
    const met = known.filter(function (machine) { return !(machine.onPerMille < asked); }).length;
    const line = $('st-copies-met');
    if (!keepers.length) { line.textContent = t('No other machine keeps copies yet.'); return; }
    const words = [t('Machines that keep your copies: {count}.').replace('{count}', keepers.length)];
    if (known.length < keepers.length) {
      words.push(t('Not watched long enough to say: {count}.').replace('{count}', keepers.length - known.length));
    }
    if (known.length && !isNaN(asked)) { words.push(t('At this level or above: {count}.').replace('{count}', met)); }
    words.push(filesMet(asked));
    line.textContent = words.join(' ').trim();
  }
  async function levelMet() {
    try {
      keepers = (await api('GET', '/api/holdings')).machines.filter(function (machine) { return !machine.thisMachine; });
    } catch (e) { return; }
    showLevelMet();
  }
