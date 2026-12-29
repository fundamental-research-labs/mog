import { zoomBesideFrozen } from './zoom-utils';

describe('zoomBesideFrozen', () => {
  it('leaves a sheet alone when its frozen columns leave room', () => {
    expect(zoomBesideFrozen(1, 0, 600)).toBe(1);
    expect(zoomBesideFrozen(1, 300, 600)).toBe(1);
    expect(zoomBesideFrozen(0.5, 600, 600)).toBe(0.5);
  });

  it('makes frozen columns that would fill the view leave a third of it', () => {
    expect(zoomBesideFrozen(1, 600, 600)).toBe(0.66);
    expect(zoomBesideFrozen(1, 600, 900)).toBe(1);
  });

  it('stays readable however wide they are, and waits for the view to have a width', () => {
    expect(zoomBesideFrozen(1, 5000, 600)).toBe(0.6);
    expect(zoomBesideFrozen(1, 600, 0)).toBe(1);
  });
});
