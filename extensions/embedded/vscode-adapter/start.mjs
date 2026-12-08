// The desktop selects a common protocol before starting the process. Refuse
// incompatible launches before installing hooks or loading extension code.
if (process.env.DOTDIR_SERVICE_PROTOCOL !== '1') {
  throw Error('Incompatible DotDir host service protocol');
}
delete process.env.DOTDIR_SERVICE_PROTOCOL;
