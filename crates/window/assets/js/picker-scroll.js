requestAnimationFrame(() => {
  document.querySelectorAll('.dialog.picker-dialog .list-row.selected')
    .forEach(row => row.scrollIntoView({ block: 'nearest' }));
  document.querySelector('.dialog.picker-dialog .picker-scope.selected')
    ?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
});
