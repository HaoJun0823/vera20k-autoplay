//! Read the retained CellClass overlay and TerrainClass picture, independently
//! of ObjectRecord. Map-pack seed entries are not the live map after harvesting,
//! wall placement/destruction or TerrainClass death.
use super::{Vertex, PickRay, CameraUniform, quad, math, ground_at, assets, voxels, gpu_models};
use crate::app::renderer_state::RendererState;
use crate::assets::pal_file::Palette;
use crate::sim::overlay_grid::OverlayGrid;
use crate::rules::overlay_types::OverlayId;
use crate::app::presentation::instances::{
    lookup_overlay_body_sprite, overlay_body_frame, overlay_display_identity,
    terrain_draw_frame_with_phobos, wall_remap_color,
};
use crate::map::{houses::HouseColorMap, lighting::CellLightGrid,
    resolved_terrain::ResolvedTerrainGrid, terrain::TerrainCell};
use crate::render::overlay_atlas::{OverlayAtlas, OverlaySpriteEntry};
use crate::rules::ruleset::RuleSet;
use crate::sim::{intern::InternedId, runtime::SimView};

fn near(eye:[f32;3],x:u16,y:u16,far:f32)->bool {
    (f32::from(x)+0.5-eye[0]).hypot(f32::from(y)+0.5-eye[1])<=far+1.
}

fn live_overlay(live:&OverlayGrid,x:u16,y:u16)->Option<(OverlayId,u8)>{
    let cell=live.cell(x,y);
    Some((cell.overlay_id?,cell.overlay_data))
}

fn sprite_uv(sprite:&OverlaySpriteEntry)->Option<[[f32;2];4]>{
    if sprite.pixel_size.iter().any(|p|!p.is_finite()||*p<1.){return None;}
    let [u,v]=sprite.uv_origin;
    let [w,h]=sprite.uv_size;
    let [dx,dy]=[w/sprite.pixel_size[0]*0.5,h/sprite.pixel_size[1]*0.5];
    Some([[u+dx,v+dy],[u+w-dx,v+dy],[u+w-dx,v+h-dy],[u+dx,v+h-dy]])
}

/// Inverse of the tactical diamond projection (60 x 30 px per cell).
/// The transparent region of the authored resource SHP stays transparent.
/// The low decal follows actual slope height rather than standing vertically.
fn resource_corners(center:[f32;3],pixels:[f32;2],grid:Option<&ResolvedTerrainGrid>)->[[f32;3];4]{
    let [w,h]=[pixels[0]/60.,pixels[1]/30.];
    [[-w,-h],[w,-h],[w,h],[-w,h]].map(|[sx,sy]|{
        let xy=[center[0]+(sx+sy)*0.5,center[1]+(sy-sx)*0.5];
        [xy[0],xy[1],ground_at(grid,xy,center[2])+0.018]
    })
}
fn append_card(out:&mut Vec<Vertex>,sprite:&OverlaySpriteEntry,center:[f32;3],
    eye:[f32;3],yaw:f32,tint:[f32;3],ray:&mut PickRay,cell:(u16,u16)){
    let Some(uv)=sprite_uv(sprite) else{return;};
    let card=math::billboard(center,eye,yaw,math::billboard_size(sprite.pixel_size,0.));
    let start=out.len();
    quad(out,card,uv,tint,3,0);
    pick_cell(ray,&out[start..],cell,center[2]);
}
fn pick_cell(ray:&mut PickRay,verts:&[Vertex],cell:(u16,u16),z:f32){
    // No fabricated actor id for TerrainClass or CellClass. Their hit may
    // request ordinary native cell attack. Keep the true owning cell even
    // when the upright card extends across another cell in world space.
    let old_depth=ray.depth;
    ray.geometry(verts,None);
    if ray.depth<old_depth && let Some(pick)=ray.pick.as_mut(){
        pick.point=[f32::from(cell.0)+0.5,f32::from(cell.1)+0.5,z];
    }
}

/// Available 3D assets for static intact trees take priority. Animated and
/// damaged terrain retains the real native frame until a model animation
/// mapping exists. Ore/walls must retain their per-cell frame semantics.
#[allow(clippy::too_many_arguments)]
fn tree_model(pack:&mut assets::Pack,renderer:&RendererState,palette:Option<&Palette>,
    name:&str,center:[f32;3],cell:(u16,u16),ray:&mut PickRay,
    solid:&mut Vec<Vertex>,glb:&mut Vec<(String,Vec<Vertex>)>,glb_count:&mut usize,
    available:usize,view:&CameraUniform,height:u32,use_gpu_instances:bool,
    cache:&mut gpu_models::Cache,draws:&mut Vec<(gpu_models::Key,gpu_models::Instance)>,model_vertices:&mut usize)->bool{
    if !view.sphere_visible(center,pack.radius_hint(name).unwrap_or(5.)){return true;}
    let gap=((center[0]-view.eye[0]).hypot(center[1]-view.eye[1])-2.).max(0.);
    if let Some((key,model))=pack.get(renderer,name,voxels::distance_tier(gap,None)){
        if !view.sphere_visible(center,model.radius()){return true;}
        match model{
            assets::Model::Vxl(lods)=>{
                let Some((tier,m))=lods.select(view,center,0.,height,None,false,available.min(3_000),available) else{return true;};
                let count=m.vertices.len();
                let cached=use_gpu_instances&&cache.queue(renderer.gpu.device(),draws,gpu_models::Key{
                        model:key.to_owned(),tier,house:crate::rules::house_colors::NO_REMAP.0,
                    },m,gpu_models::Instance::new(center,0.),palette,None);
                if cached{*model_vertices+=count;}
                else if super::full_model_fits(count,available){voxels::append_world(solid,m,center,0.,palette,None);}
                else{return true;}
                if ray.sphere_intersects(center,m.radius){
                    let previous=ray.depth;
                    ray.voxel_geometry(m,center,0.,None);
                    if ray.depth<previous&&let Some(pick)=ray.pick.as_mut(){
                        pick.point=[f32::from(cell.0)+0.5,f32::from(cell.1)+0.5,center[2]];
                    }
                }
            }
            assets::Model::Glb{mesh,tint,..} if super::full_model_fits(mesh.len(),available)=>{
                let mut verts=Vec::with_capacity(mesh.len());
                assets::append_glb(&mut verts,mesh,*tint,center,0.);
                if ray.sphere_intersects(center,model.radius()){pick_cell(ray,&verts,cell,center[2]);}
                *glb_count+=verts.len();
                glb.push((key.to_owned(),verts));
            }
            _=>{} // temporary capacity, not permission to substitute SHP
        }
        true
    }else{
        pack.is_deferred(name)
    }
}

/// Render the atlas already loaded for the tactical view. Wall connectivity,
/// damage, ore density and tree life come from the same published picture.
#[allow(clippy::too_many_arguments)]
pub(super) fn append(
    out:&mut Vec<Vertex>,atlas:&OverlayAtlas,local_cells:&[&TerrainCell],
    grid:Option<&ResolvedTerrainGrid>,pack:&mut assets::Pack,renderer:&RendererState,
    palette:Option<&Palette>,solid:&mut Vec<Vertex>,glb:&mut Vec<(String,Vec<Vertex>)>,glb_count:&mut usize,
    sim:&SimView<'_>,rules:&RuleSet,
    colors:&HouseColorMap,fallback_colors:&HouseColorMap,lighting:&CellLightGrid,
    viewer:InternedId,eye:[f32;3],yaw:f32,view:&CameraUniform,height:u32,
    revealed:impl Fn(u16,u16)->bool,ray:&mut PickRay,budget:usize,use_gpu_instances:bool,
    cache:&mut gpu_models::Cache,draws:&mut Vec<(gpu_models::Key,gpu_models::Instance)>,model_vertices:&mut usize,
){
    let registry=rules.overlay_registry();
    if let Some(live)=sim.overlay_grid(){
        // Scan local terrain cells, not the authored OverlayPack list. This
        // includes later placed walls and ore growth on formerly empty cells.
        for &c in local_cells{
            if out.len()+6>budget{break;}
            let (rx,ry)=(c.rx,c.ry);
            if !near(eye,rx,ry,view.projection[3]){continue;}
            let Some((id,data))=live_overlay(live,rx,ry) else{continue;};
            let xy=[f32::from(rx)+0.5,f32::from(ry)+0.5];
            let z=ground_at(grid,xy,super::cell_height(grid,rx,ry,[128,128],c.z));
            let center=[xy[0],xy[1],z];
            if !view.sphere_visible(center,2.)||!revealed(rx,ry){continue;}
            let cell=live.cell(rx,ry);
            let Some(flags)=registry.flags(id) else{continue;};
            // Bridges/rubble/veinhole have dedicated native draw contracts;
            // don't treat them as walls, ore or flat ground.
            if !(flags.tiberium||flags.wall||flags.crate_type){continue;}
            let slope=grid.and_then(|g|g.cell(rx,ry)).map(|c|c.slope_type);
            let Some((display,data))=overlay_display_identity(id,data,rx,ry,slope,
                Some(registry),Some(&rules.tiberium_types)) else{continue;};
            let Some(name)=registry.name(display) else{continue;};
            let frame=overlay_body_frame(flags.crate_type,data);
            let remap=|colors| if flags.wall {
                wall_remap_color(rules.ares(),cell.wall_owner,Some(viewer),
                    Some(sim.interner()),Some(colors))
            }else{None};
            let Some(sprite)=lookup_overlay_body_sprite(|key|atlas.get(key),name,frame,
                Some(flags),remap(colors),remap(fallback_colors)) else{continue;};
            let tint=lighting.overlay_tint_at((rx,ry));
            if flags.tiberium{
                if let Some(uv)=sprite_uv(sprite){
                    quad(out,resource_corners(center,sprite.pixel_size,grid),uv,tint,3,0);
                }
            }else{
                append_card(out,sprite,center,eye,yaw,tint,ray,(rx,ry));
            }
        }
    }
    let store=sim.simulation().terrain_objects();
    let solid_start=solid.len();
    let glb_start=*glb_count;
    let cached_start=*model_vertices;
    let mut objects:Vec<_>=store.objects().values().filter(|obj|{
        let (rx,ry)=obj.cell();
        obj.is_live()&&near(eye,rx,ry,view.projection[3])&&revealed(rx,ry)
            &&!grid.and_then(|g|g.cell(rx,ry)).is_some_and(|c|c.outside_playfield)
            &&!obj.veinhole().is_some_and(|v|v.dead)
    }).collect();
    objects.sort_by(|a,b|{
        let dist=|cell:(u16,u16)|(f32::from(cell.0)+0.5-eye[0]).hypot(f32::from(cell.1)+0.5-eye[1]);
        dist(a.cell()).total_cmp(&dist(b.cell())).then_with(||a.stable_id().cmp(&b.stable_id()))
    });
    for obj in objects{
        let used=out.len()+solid.len()-solid_start+*glb_count-glb_start+*model_vertices-cached_start;
        if used+6>budget{break;}
        let (rx,ry)=obj.cell();
        let name=sim.interner().resolve(obj.type_ref());
        let ty=rules.terrain_object_type_case_insensitive(name);
        let animated=ty.is_some_and(|t|t.is_animated);
        let stage=animated.then(||store.animations().get(&obj.stable_id())
            .map_or(0,|a|a.current_frame()));
        let (image,frame)=if let Some(v)=obj.veinhole(){
            ("VEINHOLE",if sim.fog().is_object_fogged(viewer,obj.stable_id()){0}else{v.shape_frame().max(0)})
        }else{
            (name,terrain_draw_frame_with_phobos(stage,obj.health(),obj.max_health(),animated,
                i32::from(rules.terrain_spawner_frame_count(name).unwrap_or(0)),obj.crumbling_frame(),
                rules.phobos()&&ty.is_some_and(|t|t.has_damaged_frames()),
                ty.and_then(|t|t.animation_length()),rules.general.condition_yellow_terrain()))
        };
        let p=obj.world_coord();
        let center=[p.x,p.y,p.z].map(|v|v as f32/math::LEPTONS);
        if !view.sphere_visible(center,5.){continue;}
        if !animated&&frame==0&&obj.veinhole().is_none(){
            let art=ty.map(|t|t.image_file()).filter(|s|!s.is_empty()&&!s.eq_ignore_ascii_case(image));
            if [Some(image),art].into_iter().flatten().any(|name|
                tree_model(pack,renderer,palette,name,center,(rx,ry),ray,
                    solid,glb,glb_count,budget-used,view,height,use_gpu_instances,cache,draws,model_vertices)){
                continue;
            }
        }
        let Some(sprite)=atlas.terrain_pieces(image,frame).0 else{continue;};
        let tint=lighting.terrain_object_tint_for_type((rx,ry),ty.is_some_and(|t|t.spawns_tiberium));
        append_card(out,sprite,center,eye,yaw,tint,ray,(rx,ry));
    }
}

#[cfg(all(test,tests_app_presentation_render))]
mod tests{
    use super::*;
    #[test]
    fn live_overlay_identity_follows_new_cells_damage_and_removal(){
        let mut grid=OverlayGrid::from_overlay_entries(&[],16,16);
        assert_eq!(live_overlay(&grid,4,5),None);
        grid.place_overlay(4,5,2,3);
        assert_eq!(live_overlay(&grid,4,5),Some((2,3)));
        grid.set_overlay_data(4,5,0x23);
        assert_eq!(live_overlay(&grid,4,5),Some((2,0x23)));
        assert_eq!(grid.clear_overlay(4,5),Some(2));
        assert_eq!(live_overlay(&grid,4,5),None);
    }
    #[test]
    fn resource_diamond_is_grounded_and_centered(){
        let c=resource_corners([10.5,20.5,2.],[60.,30.],None);
        assert!(c.iter().all(|p|(p[2]-2.018).abs()<1e-5));
        assert_eq!(c[0][0],9.5);
        assert_eq!(c[2][0],11.5);
        assert_eq!(c[1][1],19.5);
        assert_eq!(c[3][1],21.5);
    }
    #[test]
    fn wall_or_tree_card_picks_owning_cell_not_an_actor(){
        let sprite=OverlaySpriteEntry{uv_origin:[0.,0.],uv_size:[1.,1.],pixel_size:[42.,42.],
            offset_x:0.,offset_y:0.,draw_point_offset:[0,0],extended:false};
        let mut ray=PickRay{eye:[0.,2.5,0.5],dir:[1.,0.,0.],depth:math::FAR,pick:None,bounds:None};
        let mut out=vec![];
        append_card(&mut out,&sprite,[4.5,2.5,0.],ray.eye,0.,[1.;3],&mut ray,(4,2));
        assert_eq!(out.len(),6);
        let pick=ray.pick.unwrap();
        assert_eq!(pick.target,None);
        assert_eq!(pick.point,[4.5,2.5,0.]);
    }
}
