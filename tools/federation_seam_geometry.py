#!/usr/bin/env python3
"""Offline ownership proof for a possible padded region layout.

This is NOT a runtime splitter, new map format or traversable seam. A padded
native allocation can represent every source playable cell; normalized stock
LocalSize necessarily leaves a one-lattice-column overlap on the left.
That extra column needs an independent ownership mask and safe movement
handoff before any padded native maps may be used.
"""
import argparse
import json

from tools.federation_split import cells, local, playable, project, route


def padded_local(n, u, v, pad=8):
    """Map a region's half-open logical rectangle into its padded native Size."""
    if not (0 <= u < 2*n and 0 <= v < 2*n and (u+v)%2 == 1 and pad >= 5):
        return None
    return local(n+2*pad,u+2*pad,v+2*pad)


def native_playable(n, xy, pad=8):
    """Flat height-zero exact stock LocalSize arithmetic, with native caps."""
    size=n+2*pad
    # left=pad-1,top=pad,width=n+1,height=n-1
    left,top=pad-1,pad
    width=min(n+1,size-left-2)
    height=min(n-1,size-top-6)
    u,v=project(size,*xy)
    return 2*left < u < 2*(left+width) and 2*top <= v <= 2*(top+height)+1


def prove(size, axis, pad=8):
    if not 2 <= axis <= 5 or size%axis or size//axis<16 or size>500 or pad<5 or size//axis+2*pad>500:
        raise ValueError("need a divisible square source and stock-valid padded native size")
    n=size//axis
    pitch=2*n
    source_count=missing_allocation=missing_guard=covered=0
    for xy in cells(size):
        if not playable(size,xy):
            continue
        source_count+=1
        old=route(n,axis,xy)
        if old is None:
            missing_allocation+=1
        elif not playable(n,old[1]):
            missing_guard+=1
        u,v=project(size,*xy)
        lx,ly=u%pitch,v%pitch
        point=padded_local(n,lx,ly,pad)
        if point is None or not native_playable(n,point,pad):
            raise ValueError(f"padded allocation cannot cover {xy}")
        pu,pv=project(n+2*pad,*point)
        if (pu,pv)!=(lx+2*pad,ly+2*pad):
            raise ValueError("coordinate round trip failed")
        covered+=1
    # Verify exact rectangular native playfield shape, including its
    # necessarily overlapping left column. No runtime ownership of it.
    overlap=0
    for xy in cells(n+2*pad):
        if native_playable(n,xy,pad):
            u,v=project(n+2*pad,*xy)
            if not (2*pad<=u<2*pad+pitch and 2*pad<=v<2*pad+pitch):
                if u!=2*pad-1 or not 2*pad<=v<2*pad+pitch:
                    raise ValueError("unexpected native playable spill")
                overlap+=1
    return dict(source_size=size,axis=axis,padded_native_size=n+2*pad,
                source_playable_cells=source_count,legacy_missing_allocation=missing_allocation,
                legacy_missing_playable_guard=missing_guard,
                legacy_covered=source_count-missing_allocation-missing_guard,
                padded_covered=covered,extra_native_left_column_cells_per_tile=overlap,
                runtime_enabled=False,requires_independent_ownership_mask=True)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--size",type=int,default=500)
    p.add_argument("--axis",type=int,default=2)
    p.add_argument("--pad",type=int,default=8)
    a=p.parse_args()
    print(json.dumps(prove(a.size,a.axis,a.pad),indent=2))


if __name__=="__main__":
    main()
