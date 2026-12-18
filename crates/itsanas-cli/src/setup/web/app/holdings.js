
  // Which machine holds what, for whom (/api/holdings). Read when the section
  // opens, never on a timer: it walks what this machine holds.
  function gigabytes(bytes) { return (bytes / 1e9).toFixed(1) + ' GB'; }
  function holdingLine(words) {
    const item = document.createElement('li');
    item.textContent = words.join(' \u00b7 ');
    return item;
  }
  function machineWords(machine) {
    const words = [machine.device, machine.thisMachine ? t('this machine')
      : machine.sameAccount ? t('your machine') : t('a machine of another account')];
    words.push(t('{count} chunks of this account').replace('{count}', machine.chunks));
    if (!machine.thisMachine) {
      if (machine.counted) { words.push(t('counted')); }
      else if (machine.lastSeen) {
        words.push(t('not counted, last heard {when}').replace('{when}', new Date(machine.lastSeen * 1000).toLocaleString()));
      } else { words.push(t('not counted')); }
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
