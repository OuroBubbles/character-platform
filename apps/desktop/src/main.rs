mod p001;
mod mouse_grab;
mod interactive;
mod anim_track;
mod soft_tissue;
mod cloth_vita;
mod hair_vita;
mod bust_vita;
mod vita_l3;
mod view;
mod view_live;
mod view_adjust;
mod view_play;
mod view_switch;
mod view_project;
mod view_visibility;
mod view_morph;
mod view_pick;
mod view_stage;
mod view_record;
mod view_lights;
mod view_body;
mod view_textures;
mod view_bust;
mod view_import;
mod view_browser;
mod view_shape_proxies;
mod view_shape_soft;
mod view_props;
mod view_writeback;
mod view_timeline;
mod view_blend;
mod view_events;
mod view_face_refit;
mod view_rain;
mod view_rain_physics;
mod view_rocketbox;
mod view_rocketbox_physics;
mod bitmap_font;

use std::path::PathBuf;

use anyhow::{bail, Context, Result};

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let cmd = args.next().unwrap_or_else(|| "p001".into());
    match cmd.as_str() {
        "p001" | "sim" | "render" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001");
            let mut asset = default_asset();
            let mut render = cmd != "sim";
            let mut hz = 120u32;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--hz" => {
                        hz = args
                            .next()
                            .context("--hz needs a number")?
                            .parse()
                            .context("invalid --hz")?;
                    }
                    "--no-render" => render = false,
                    "--render" => render = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            p001::run(p001::RunOptions {
                asset,
                out,
                render,
                hz,
            })
        }
        "mouse" | "mouse-grab" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-mouse");
            let mut asset = default_asset();
            let mut render = true;
            let mut hz = 120u32;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--hz" => {
                        hz = args
                            .next()
                            .context("--hz needs a number")?
                            .parse()
                            .context("invalid --hz")?;
                    }
                    "--no-render" => render = false,
                    "--render" => render = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            mouse_grab::run(mouse_grab::MouseRunOptions {
                asset,
                out,
                render,
                hz,
            })
        }
        "anim" | "anim-track" | "wave" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-anim-r2");
            let mut asset = default_asset();
            let mut render = true;
            let mut hz = 120u32;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--hz" => {
                        hz = args
                            .next()
                            .context("--hz needs a number")?
                            .parse()
                            .context("invalid --hz")?;
                    }
                    "--no-render" => render = false,
                    "--render" => render = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            anim_track::run(anim_track::AnimRunOptions {
                asset,
                out,
                render,
                hz,
                vita_front_camera: false,
            })
        }
        "vita" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-vita");
            let mut asset = default_vita_asset();
            let mut render = true;
            let mut hz = 120u32;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--hz" => {
                        hz = args
                            .next()
                            .context("--hz needs a number")?
                            .parse()
                            .context("invalid --hz")?;
                    }
                    "--no-render" => render = false,
                    "--render" => render = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            anim_track::run(anim_track::AnimRunOptions {
                asset,
                out,
                render,
                hz,
                vita_front_camera: true,
            })
        }

        "soft" | "soft-tissue" | "p002" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p002-soft-scratch");
            let mut asset = default_asset();
            let mut render = true;
            let mut hz = 120u32;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--hz" => {
                        hz = args
                            .next()
                            .context("--hz needs a number")?
                            .parse()
                            .context("invalid --hz")?;
                    }
                    "--no-render" => render = false,
                    "--render" => render = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            soft_tissue::run(soft_tissue::SoftRunOptions {
                asset,
                out,
                render,
                hz,
            })
        }
        "cloth" | "skirt" | "p002-cloth" | "vita-cloth" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p002-cloth-vita-scratch");
            let mut asset = default_vita_asset();
            let mut render = true;
            let mut hz = 120u32;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--hz" => {
                        hz = args
                            .next()
                            .context("--hz needs a number")?
                            .parse()
                            .context("invalid --hz")?;
                    }
                    "--no-render" => render = false,
                    "--render" => render = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            cloth_vita::run(cloth_vita::ClothRunOptions {
                asset,
                out,
                render,
                hz,
            })
        }
        "hair" | "hair-vita" | "p002-hair" | "vita-hair" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p002-hair-vita-scratch");
            let mut asset = default_vita_asset();
            let mut render = true;
            let mut hz = 120u32;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--hz" => {
                        hz = args
                            .next()
                            .context("--hz needs a number")?
                            .parse()
                            .context("invalid --hz")?;
                    }
                    "--no-render" => render = false,
                    "--render" => render = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            hair_vita::run(hair_vita::HairRunOptions {
                asset,
                out,
                render,
                hz,
            })
        }
        "bust" | "bust-vita" | "p002-bust" | "vita-bust" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p002-bust-vita-scratch");
            let mut asset = default_vita_asset();
            let mut render = true;
            let mut hz = 120u32;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--hz" => {
                        hz = args
                            .next()
                            .context("--hz needs a number")?
                            .parse()
                            .context("invalid --hz")?;
                    }
                    "--no-render" => render = false,
                    "--render" => render = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            bust_vita::run(bust_vita::BustRunOptions {
                asset,
                out,
                render,
                hz,
            })
        }
        "l3" | "vita-l3" | "p002-l3" | "combined" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p002-vita-l3-scratch");
            let mut asset = default_vita_asset();
            let mut render = true;
            let mut hz = 120u32;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--hz" => {
                        hz = args
                            .next()
                            .context("--hz needs a number")?
                            .parse()
                            .context("invalid --hz")?;
                    }
                    "--no-render" => render = false,
                    "--render" => render = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            vita_l3::run(vita_l3::L3RunOptions {
                asset,
                out,
                render,
                hz,
            })
        }
        "l3-r2" | "vita-l3-r2" | "p002-l3-r2" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p002-vita-l3-r2-scratch");
            let mut asset = default_vita_asset();
            let mut render = true;
            let mut hz = 120u32;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--hz" => {
                        hz = args
                            .next()
                            .context("--hz needs a number")?
                            .parse()
                            .context("invalid --hz")?;
                    }
                    "--no-render" => render = false,
                    "--render" => render = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            vita_l3::run_r2(vita_l3::L3RunOptions {
                asset,
                out,
                render,
                hz,
            })
        }
        "view-pick" | "pick" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-pick-scratch");
            let mut asset = default_vita_asset();
            let mut capture = false;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_pick_out(&mut out);
            view_pick::run(view_pick::PickViewOptions {
                asset,
                out,
                capture,
            })
        }
        "view-morph" | "morph" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-morph-scratch");
            let mut asset = default_vita_asset();
            let mut capture = false;
            let mut morph: Option<String> = None;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--morph" | "--target" => {
                        morph = Some(args.next().context("--morph needs a name")?)
                    }
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_morph_out(&mut out);
            view_morph::run(view_morph::MorphViewOptions {
                asset,
                out,
                capture,
                morph,
            })
        }
        "view-visibility" | "visibility" | "vis" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-visibility-scratch");
            let mut asset = default_vita_asset();
            let mut capture = false;
            let mut part: Option<String> = None;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--part" => part = Some(args.next().context("--part needs a name")?),
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_visibility_out(&mut out);
            view_visibility::run(view_visibility::VisibilityViewOptions {
                asset,
                out,
                capture,
                part,
            })
        }
        "view-lights" | "lights" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-lights-scratch");
            let mut asset = default_vita_asset();
            let mut capture = false;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_lights_out(&mut out);
            view_lights::run(view_lights::LightsViewOptions { asset, out, capture })
        }
        "view-body" | "body" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-body-scratch");
            let mut asset = default_body_asset();
            let mut capture = false;
            let mut shape: Option<String> = None;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--shape" | "--morph" | "--target" => {
                        shape = Some(args.next().context("--shape needs a name")?)
                    }
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_body_out(&mut out);
            view_body::run(view_body::BodyViewOptions {
                asset,
                out,
                capture,
                shape,
            })
        }
        "view-textures" | "textures" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-textures-scratch");
            let mut asset = default_asset();
            let mut vita = default_vita_asset();
            let mut capture = false;
            let mut vita_check = false;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--vita" => vita = PathBuf::from(args.next().context("--vita needs a path")?),
                    "--capture" => capture = true,
                    "--vita-check" => {
                        vita_check = true;
                        capture = true;
                    }
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_textures_out(&mut out);
            view_textures::run(view_textures::TextureViewOptions {
                asset,
                vita,
                out,
                capture,
                vita_check,
            })
        }
        "view-bust" | "body-bust" | "large-bust" | "view-cupsize" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-bust-scratch");
            let mut asset = default_body_asset();
            let mut capture = false;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_bust_out(&mut out);
            view_bust::run(view_bust::BustViewOptions {
                asset,
                out,
                capture,
            })
        }
        "view-import" | "import" | "view-convert" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-import-scratch");
            let mut asset = view_import::default_fbx_source();
            let mut capture = false;
            let mut shot_only = None;
            let mut wave_peak = false;
            let mut force_convert = false;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--capture" => capture = true,
                    "--shot-only" => {
                        shot_only = Some(args.next().context("--shot-only needs a filename")?)
                    }
                    "--wave-peak" => wave_peak = true,
                    "--force" | "--force-convert" => force_convert = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_import_out(&mut out);
            view_import::run(view_import::ImportViewOptions {
                asset,
                out,
                capture,
                shot_only,
                wave_peak,
                force_convert,
            })
        }
        "view-browser" | "browser" | "view-library" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-browser-scratch");
            let mut capture = false;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_browser_out(&mut out);
            view_browser::run(view_browser::BrowserViewOptions { out, capture })
        }

        "view-shape-proxies" | "shape-proxies" | "view-proxies" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p003-shape-proxies-scratch");
            let mut capture = false;
            let mut asset = default_body_asset();
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_shape_proxies_out(&mut out);
            view_shape_proxies::run(view_shape_proxies::ShapeProxiesViewOptions {
                asset,
                out,
                capture,
            })
        }
        "view-shape-soft" | "shape-soft" | "view-soft-shape" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p003-shape-soft-scratch");
            let mut capture = false;
            let mut asset = default_body_asset();
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_shape_soft_out(&mut out);
            view_shape_soft::run(view_shape_soft::ShapeSoftViewOptions {
                asset,
                out,
                capture,
            })
        }
        "view-props" | "props" | "view-prop" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p004-props-scratch");
            let mut capture = false;
            let mut asset = default_asset();
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_props_out(&mut out);
            view_props::run(view_props::PropsViewOptions {
                asset,
                out,
                capture,
            })
        }
        "view-writeback" | "writeback" | "view-live-writeback" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p005-writeback-scratch");
            let mut capture = false;
            let mut asset = default_writeback_asset();
            let mut clip = "arm_wave".to_string();
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--clip" => clip = args.next().context("--clip needs a name")?,
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_writeback_out(&mut out);
            view_writeback::run(view_writeback::WritebackViewOptions {
                asset,
                out,
                clip,
                capture,
            })
        }
        "view-timeline" | "timeline" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p005-timeline-scratch");
            let mut capture = false;
            let mut asset = default_asset();
            let mut clip = "arm_wave".to_string();
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--clip" => clip = args.next().context("--clip needs a name")?,
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_timeline_out(&mut out);
            view_timeline::run(view_timeline::TimelineViewOptions {
                asset,
                out,
                clip,
                capture,
            })
        }
        "view-blend" | "blend" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p005-blend-scratch");
            let mut capture = false;
            let mut asset = default_asset();
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_blend_out(&mut out);
            view_blend::run(view_blend::BlendViewOptions {
                asset,
                out,
                capture,
            })
        }
        "view-events" | "events" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p005-events-scratch");
            let mut capture = false;
            let mut asset = default_asset();
            let mut clip = "arm_wave".to_string();
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--clip" => clip = args.next().context("--clip needs a name")?,
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_events_out(&mut out);
            view_events::run(view_events::EventsViewOptions {
                asset,
                out,
                clip,
                capture,
            })
        }
        "view-face-refit" | "face-refit" | "view-face" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-face-refit-r2-scratch");
            let mut capture = false;
            let mut asset = default_face_shapes_asset();
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_face_refit_out(&mut out);
            view_face_refit::run(view_face_refit::FaceRefitViewOptions {
                asset,
                out,
                capture,
            })
        }
        "view-rain" | "rain" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-rain-scratch");
            let mut asset = view_rain::default_rain_asset();
            let mut capture = false;
            let mut render = true;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--capture" => capture = true,
                    "--no-render" => render = false,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            let _ = capture;
            // Default --out is scratch. Official stills use an explicit
            // --out /workspace/character-platform-preview-p001-view-rain.
            if !std::env::args().any(|a| a == "--out")
                && out.ends_with("p001-view-rain")
            {
                out = PathBuf::from("/workspace/character-platform-preview-p001-view-rain-scratch");
            }
            view_rain::run(view_rain::RainViewOptions {
                asset,
                out,
                render,
            })
        }
        "view-rain-physics" | "rain-physics" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-rain-physics-scratch");
            let mut asset = view_rain::default_rain_asset();
            let mut render = true;
            let mut hz = 120u32;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--hz" => {
                        hz = args
                            .next()
                            .context("--hz needs a number")?
                            .parse()
                            .context("invalid --hz")?;
                    }
                    "--no-render" => render = false,
                    "--render" => render = true,
                    "--capture" => {}
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            // Default --out is scratch. Official stills use an explicit
            // --out /workspace/character-platform-preview-p001-view-rain-physics.
            if !std::env::args().any(|a| a == "--out")
                && out.ends_with("p001-view-rain-physics")
            {
                out = PathBuf::from("/workspace/character-platform-preview-p001-view-rain-physics-scratch");
            }
            protect_rain_physics_out(&mut out);
            view_rain_physics::run(view_rain_physics::RainPhysicsOptions {
                asset,
                out,
                render,
                hz,
            })
        }
        "view-rocketbox" | "rocketbox" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-rocketbox-scratch");
            let mut asset = view_rocketbox::default_rocketbox_asset();
            let mut capture = false;
            let mut render = true;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--capture" => capture = true,
                    "--no-render" => render = false,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            let _ = capture;
            // Default --out is scratch. Official stills use an explicit
            // --out /workspace/character-platform-preview-p001-view-rocketbox.
            if !std::env::args().any(|a| a == "--out")
                && out.ends_with("p001-view-rocketbox")
            {
                out = PathBuf::from("/workspace/character-platform-preview-p001-view-rocketbox-scratch");
            }
            view_rocketbox::run(view_rocketbox::RocketboxViewOptions {
                asset,
                out,
                render,
            })
        }
        "view-rocketbox-physics" | "rocketbox-physics" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-rocketbox-physics-scratch");
            let mut asset = view_rocketbox::default_rocketbox_asset();
            let mut render = true;
            let mut hz = 120u32;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--hz" => {
                        hz = args
                            .next()
                            .context("--hz needs a number")?
                            .parse()
                            .context("invalid --hz")?;
                    }
                    "--no-render" => render = false,
                    "--render" => render = true,
                    "--capture" => {}
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            // Default --out is scratch. Official stills use an explicit
            // --out /workspace/character-platform-preview-p001-view-rocketbox-physics.
            if !std::env::args().any(|a| a == "--out")
                && out.ends_with("p001-view-rocketbox-physics")
            {
                out = PathBuf::from("/workspace/character-platform-preview-p001-view-rocketbox-physics-scratch");
            }
            protect_rocketbox_physics_out(&mut out);
            view_rocketbox_physics::run(view_rocketbox_physics::RocketboxPhysicsOptions {
                asset,
                out,
                render,
                hz,
            })
        }
        "view-stage" | "stage" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-stage-scratch");
            let mut capture = false;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_stage_out(&mut out);
            view_stage::run(view_stage::StageViewOptions { out, capture, pick: false, project: false, project_r2: false, record: false, record_file: PathBuf::new(), project_file: PathBuf::new() })
        }
        "view-stage-pick" | "stage-pick" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-stage-pick-scratch");
            let mut capture = false;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_stage_pick_out(&mut out);
            view_stage::run(view_stage::StageViewOptions { out, capture, pick: true, project: false, project_r2: false, record: false, record_file: PathBuf::new(), project_file: PathBuf::new() })
        }
        "view-stage-project" | "stage-project" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-stage-project-scratch");
            let mut capture = false;
            let mut project = PathBuf::new();
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--project" | "--file" => {
                        project = PathBuf::from(args.next().context("--project needs a path")?)
                    }
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_stage_project_out(&mut out);
            if project.as_os_str().is_empty() {
                project = out.join("stage-project.json");
            }
            view_stage::run(view_stage::StageViewOptions {
                out,
                capture,
                pick: false,
                project: true,
                project_r2: false,
                record: false,
                record_file: PathBuf::new(),
                project_file: project,
            })
        }
        "view-stage-project-r2" | "stage-project-r2" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-stage-project-r2-scratch");
            let mut capture = false;
            let mut project = PathBuf::new();
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--project" | "--file" => {
                        project = PathBuf::from(args.next().context("--project needs a path")?)
                    }
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_stage_project_r2_out(&mut out);
            if project.as_os_str().is_empty() {
                project = out.join("stage-project.json");
            }
            view_stage::run(view_stage::StageViewOptions {
                out,
                capture,
                pick: false,
                project: true,
                project_r2: true,
                record: false,
                record_file: PathBuf::new(),
                project_file: project,
            })
        }
        "view-stage-record" | "stage-record" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-stage-record-scratch");
            let mut capture = false;
            let mut rec = PathBuf::new();
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--project" | "--file" | "--recording" => {
                        rec = PathBuf::from(args.next().context("--recording needs a path")?)
                    }
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_stage_record_out(&mut out);
            if rec.as_os_str().is_empty() {
                rec = out.join("stage-recording.json");
            }
            view_stage::run(view_stage::StageViewOptions {
                out,
                capture,
                pick: false,
                project: false,
                project_r2: false,
                record: true,
                record_file: rec,
                project_file: PathBuf::new(),
            })
        }
        "view-project-r2" | "project-r2" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-project-r2-scratch");
            let mut capture = false;
            let mut project = PathBuf::new();
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--project" | "--file" => {
                        project = PathBuf::from(args.next().context("--project needs a path")?)
                    }
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_project_r2_out(&mut out);
            if project.as_os_str().is_empty() {
                project = out.join("project.json");
            }
            // Never point --project at the accepted schema-1 file by default.
            view_project::run(view_project::ProjectViewOptions {
                out,
                project,
                capture,
                r2: true,
            })
        }
        "view-project" | "project" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-project-scratch");
            let mut capture = false;
            let mut project = PathBuf::new();
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--project" | "--file" => {
                        project = PathBuf::from(args.next().context("--project needs a path")?)
                    }
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_project_out(&mut out);
            if project.as_os_str().is_empty() {
                project = out.join("project.json");
            }
            view_project::run(view_project::ProjectViewOptions {
                out,
                project,
                capture,
                r2: false,
            })
        }
        "view-switch" | "switch" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-switch-scratch");
            let mut capture = false;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_switch_out(&mut out);
            view_switch::run(view_switch::SwitchViewOptions { out, capture })
        }
        "view-record" | "record" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-record-scratch");
            let mut asset = default_vita_asset();
            let mut capture = false;
            let mut clip = "arm_wave".to_string();
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--clip" => clip = args.next().context("--clip needs a name")?,
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_record_out(&mut out);
            view_record::run(view_record::RecordViewOptions {
                asset,
                out,
                clip,
                capture,
                dense: false,
            })
        }
        "view-record-r2" | "record-r2" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-record-r2-scratch");
            let mut asset = default_vita_asset();
            let mut capture = false;
            let mut clip = "arm_wave".to_string();
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--clip" => clip = args.next().context("--clip needs a name")?,
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_record_r2_out(&mut out);
            view_record::run(view_record::RecordViewOptions {
                asset,
                out,
                clip,
                capture,
                dense: true,
            })
        }
        "view-play" | "play" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-play-scratch");
            let mut asset = default_vita_asset();
            let mut capture = false;
            let mut clip = "arm_wave".to_string();
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--clip" => clip = args.next().context("--clip needs a name")?,
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_play_out(&mut out);
            view_play::run(view_play::PlayViewOptions {
                asset,
                out,
                clip,
                capture,
            })
        }
        "view-adjust" | "adjust-live" => {
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-adjust-scratch");
            let mut asset = default_vita_asset();
            let mut capture = false;
            let mut bone_name: Option<String> = None;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--bone" => bone_name = Some(args.next().context("--bone needs a name")?),
                    "--capture" => capture = true,
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            protect_adjust_out(&mut out);
            view_adjust::run(view_adjust::AdjustViewOptions {
                asset,
                out,
                bone: bone_name,
                capture,
            })
        }
        "view" | "adjust" | "viewer" | "view-live" | "live" => {
            let live_cmd = matches!(cmd.as_str(), "view-live" | "live");
            let mut out = PathBuf::from("/workspace/character-platform-preview-p001-view-scratch");
            let mut asset = default_vita_asset();
            let mut asset_set = false;
            let mut render = true;
            let mut live = live_cmd;
            let mut capture = false;
            let mut edit = false;
            let mut play = false;
            let mut switch_chars = false;
            let mut project_mode = false;
            let mut project_r2 = false;
            let mut project_file: Option<PathBuf> = None;
            let mut visibility_mode = false;
            let mut lights_mode = false;
            let mut body_mode = false;
            let mut bust_mode = false;
            let mut import_mode = false;
            let mut browser_mode = false;
            let mut shape_proxies_mode = false;
            let mut shape_soft_mode = false;
            let mut props_mode = false;
            let mut writeback_mode = false;
            let mut timeline_mode = false;
            let mut blend_mode = false;
            let mut events_mode = false;
            let mut face_refit_mode = false;
            let mut vis_part: Option<String> = None;
            let mut morph_mode = false;
            let mut morph_name: Option<String> = None;
            let mut pick_mode = false;
            let mut stage_mode = false;
            let mut stage_pick_mode = false;
            let mut stage_project_mode = false;
            let mut stage_project_r2_mode = false;
            let mut stage_record_mode = false;
            let mut record_mode = false;
            let mut record_r2_mode = false;
            let mut clip_name = "arm_wave".to_string();
            let mut pose: Option<PathBuf> = None;
            let mut bone_name: Option<String> = None;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = PathBuf::from(args.next().context("--out needs a path")?),
                    "--asset" => {
                        asset = PathBuf::from(args.next().context("--asset needs a path")?);
                        asset_set = true;
                    }
                    "--pose" => pose = Some(PathBuf::from(args.next().context("--pose needs a path")?)),
                    "--bone" => bone_name = Some(args.next().context("--bone needs a name")?),
                    "--part" => vis_part = Some(args.next().context("--part needs a name")?),
                    "--no-render" => render = false,
                    "--render" => render = true,
                    "--live" => live = true,
                    "--edit" | "--bones" => {
                        live = true;
                        edit = true;
                    }
                    "--play" => {
                        live = true;
                        play = true;
                    }
                    "--record" | "--record-mode" => {
                        live = true;
                        record_mode = true;
                    }
                    "--record-r2" | "--record-r2-mode" => {
                        live = true;
                        record_r2_mode = true;
                    }
                    "--switch" => {
                        live = true;
                        switch_chars = true;
                    }
                    "--visibility" | "--parts" => {
                        live = true;
                        visibility_mode = true;
                    }
                    "--lights" | "--lights-mode" => {
                        live = true;
                        lights_mode = true;
                    }
                    "--body" | "--body-mode" | "--body-shape" => {
                        live = true;
                        body_mode = true;
                    }
                    "--large-bust" | "--cupsize" | "--view-bust" => {
                        live = true;
                        bust_mode = true;
                    }
                    "--import" | "--import-mode" | "--view-import" => {
                        live = true;
                        import_mode = true;
                    }
                    "--browser" | "--browser-mode" | "--view-browser" => {
                        live = true;
                        browser_mode = true;
                    }
                    "--shape-proxies" | "--shape-proxy" | "--view-shape-proxies" => {
                        live = true;
                        shape_proxies_mode = true;
                    }
                    "--shape-soft" | "--shape-soft-mode" | "--view-shape-soft" => {
                        live = true;
                        shape_soft_mode = true;
                    }
                    "--props" | "--props-mode" | "--view-props" => {
                        live = true;
                        props_mode = true;
                    }
                    "--writeback" | "--writeback-mode" | "--view-writeback" => {
                        live = true;
                        writeback_mode = true;
                    }
                    "--timeline" | "--timeline-mode" | "--view-timeline" => {
                        live = true;
                        timeline_mode = true;
                    }
                    "--blend" | "--blend-mode" | "--view-blend" => {
                        live = true;
                        blend_mode = true;
                    }
                    "--events" | "--events-mode" | "--view-events" => {
                        live = true;
                        events_mode = true;
                    }
                    "--face-refit" | "--face" | "--view-face-refit" | "--view-face" => {
                        live = true;
                        face_refit_mode = true;
                    }
                    "--pick" | "--pick-mode" => {
                        live = true;
                        pick_mode = true;
                    }
                    "--stage" | "--stage-mode" => {
                        live = true;
                        stage_mode = true;
                    }
                    "--stage-pick" | "--stage-pick-mode" => {
                        live = true;
                        stage_pick_mode = true;
                    }
                    "--stage-project" | "--stage-project-mode" => {
                        live = true;
                        stage_project_mode = true;
                    }
                    "--stage-project-r2" | "--stage-project-r2-mode" => {
                        live = true;
                        stage_project_r2_mode = true;
                    }
                    "--stage-record" | "--stage-record-mode" => {
                        live = true;
                        stage_record_mode = true;
                    }
                    "--morph-mode" | "--morphs" => {
                        live = true;
                        morph_mode = true;
                    }
                    "--morph" | "--target" => {
                        live = true;
                        morph_mode = true;
                        morph_name = Some(args.next().context("--morph needs a name")?);
                    }
                    "--project-mode" => {
                        live = true;
                        project_mode = true;
                    }
                    "--project-r2" => {
                        live = true;
                        project_r2 = true;
                    }
                    "--project" | "--project-file" => {
                        live = true;
                        project_mode = true;
                        if let Some(p) = args.next() {
                            if p.starts_with('-') {
                                // bare --project as a mode flag; put the option back if we could — treat as mode only
                                // (cannot unread easily). Unknown dashed tokens shouldn't follow --project.
                                bail!("--project needs a path (or use --project-mode)");
                            }
                            project_file = Some(PathBuf::from(p));
                        } else {
                            // end of args: project mode, default file
                        }
                    }
                    "--clip" => clip_name = args.next().context("--clip needs a name")?,
                    "--capture" => {
                        live = true;
                        capture = true;
                    }
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            if record_r2_mode {
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-adjust-scratch")
                    || out.ends_with("p001-view-adjust")
                    || out.ends_with("p001-view-play-scratch")
                    || out.ends_with("p001-view-play")
                    || out.ends_with("p001-view-switch-scratch")
                    || out.ends_with("p001-view-switch")
                    || out.ends_with("p001-view-project-scratch")
                    || out.ends_with("p001-view-project")
                    || out.ends_with("p001-view-project-r2-scratch")
                    || out.ends_with("p001-view-project-r2")
                    || out.ends_with("p001-view-visibility-scratch")
                    || out.ends_with("p001-view-visibility")
                    || out.ends_with("p001-view-morph-scratch")
                    || out.ends_with("p001-view-body-scratch")
                    || out.ends_with("p001-view-textures-scratch")
                    || out.ends_with("p001-view-bust-scratch")
                    || out.ends_with("p001-view-import-scratch")
                    || out.ends_with("p001-view-browser-scratch")
                    || out.ends_with("p001-view-morph")
                    || out.ends_with("p001-view-body")
                    || out.ends_with("p001-view-textures")
                    || out.ends_with("p001-view-bust")
                    || out.ends_with("p001-view-import")
                    || out.ends_with("p001-view-browser")
                    || out.ends_with("p003-shape-proxies")
                    || out.ends_with("p003-shape-proxies-scratch")
                    || out.ends_with("p003-shape-soft")
                    || out.ends_with("p003-shape-soft-scratch")
                    || out.ends_with("p004-props")
                    || out.ends_with("p004-props-scratch")
                    || out.ends_with("p005-writeback")
                    || out.ends_with("p005-writeback-scratch")
                    || out.ends_with("p005-timeline")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                    || out.ends_with("p001-view-pick-scratch")
                    || out.ends_with("p001-view-pick")
                    || out.ends_with("p001-stage-scratch")
                    || out.ends_with("p001-stage")
                    || out.ends_with("p001-stage-pick-scratch")
                    || out.ends_with("p001-stage-pick")
                    || out.ends_with("p001-stage-project-scratch")
                    || out.ends_with("p001-stage-project")
                    || out.ends_with("p001-record-scratch")
                    || out.ends_with("p001-record")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-record-r2-scratch");
                }
                protect_record_r2_out(&mut out);
                view_record::run(view_record::RecordViewOptions {
                    asset,
                    out,
                    clip: clip_name,
                    capture,
                    dense: true,
                })
            } else if record_mode {
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-adjust-scratch")
                    || out.ends_with("p001-view-adjust")
                    || out.ends_with("p001-view-play-scratch")
                    || out.ends_with("p001-view-play")
                    || out.ends_with("p001-view-switch-scratch")
                    || out.ends_with("p001-view-switch")
                    || out.ends_with("p001-view-project-scratch")
                    || out.ends_with("p001-view-project")
                    || out.ends_with("p001-view-project-r2-scratch")
                    || out.ends_with("p001-view-project-r2")
                    || out.ends_with("p001-view-visibility-scratch")
                    || out.ends_with("p001-view-visibility")
                    || out.ends_with("p001-view-morph-scratch")
                    || out.ends_with("p001-view-body-scratch")
                    || out.ends_with("p001-view-textures-scratch")
                    || out.ends_with("p001-view-bust-scratch")
                    || out.ends_with("p001-view-import-scratch")
                    || out.ends_with("p001-view-browser-scratch")
                    || out.ends_with("p001-view-morph")
                    || out.ends_with("p001-view-body")
                    || out.ends_with("p001-view-textures")
                    || out.ends_with("p001-view-bust")
                    || out.ends_with("p001-view-import")
                    || out.ends_with("p001-view-browser")
                    || out.ends_with("p003-shape-proxies")
                    || out.ends_with("p003-shape-proxies-scratch")
                    || out.ends_with("p003-shape-soft")
                    || out.ends_with("p003-shape-soft-scratch")
                    || out.ends_with("p004-props")
                    || out.ends_with("p004-props-scratch")
                    || out.ends_with("p005-writeback")
                    || out.ends_with("p005-writeback-scratch")
                    || out.ends_with("p005-timeline")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                    || out.ends_with("p001-view-pick-scratch")
                    || out.ends_with("p001-view-pick")
                    || out.ends_with("p001-stage-scratch")
                    || out.ends_with("p001-stage")
                    || out.ends_with("p001-stage-pick-scratch")
                    || out.ends_with("p001-stage-pick")
                    || out.ends_with("p001-stage-project-scratch")
                    || out.ends_with("p001-stage-project")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-record-scratch");
                }
                protect_record_out(&mut out);
                view_record::run(view_record::RecordViewOptions {
                    asset,
                    out,
                    clip: clip_name,
                    capture,
                    dense: false,
                })
            } else if stage_record_mode {
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-adjust-scratch")
                    || out.ends_with("p001-view-adjust")
                    || out.ends_with("p001-view-play-scratch")
                    || out.ends_with("p001-view-play")
                    || out.ends_with("p001-view-switch-scratch")
                    || out.ends_with("p001-view-switch")
                    || out.ends_with("p001-view-project-scratch")
                    || out.ends_with("p001-view-project")
                    || out.ends_with("p001-view-project-r2-scratch")
                    || out.ends_with("p001-view-project-r2")
                    || out.ends_with("p001-view-visibility-scratch")
                    || out.ends_with("p001-view-visibility")
                    || out.ends_with("p001-view-morph-scratch")
                    || out.ends_with("p001-view-body-scratch")
                    || out.ends_with("p001-view-textures-scratch")
                    || out.ends_with("p001-view-bust-scratch")
                    || out.ends_with("p001-view-import-scratch")
                    || out.ends_with("p001-view-browser-scratch")
                    || out.ends_with("p001-view-morph")
                    || out.ends_with("p001-view-body")
                    || out.ends_with("p001-view-textures")
                    || out.ends_with("p001-view-bust")
                    || out.ends_with("p001-view-import")
                    || out.ends_with("p001-view-browser")
                    || out.ends_with("p003-shape-proxies")
                    || out.ends_with("p003-shape-proxies-scratch")
                    || out.ends_with("p003-shape-soft")
                    || out.ends_with("p003-shape-soft-scratch")
                    || out.ends_with("p004-props")
                    || out.ends_with("p004-props-scratch")
                    || out.ends_with("p005-writeback")
                    || out.ends_with("p005-writeback-scratch")
                    || out.ends_with("p005-timeline")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                    || out.ends_with("p001-view-pick-scratch")
                    || out.ends_with("p001-view-pick")
                    || out.ends_with("p001-stage-scratch")
                    || out.ends_with("p001-stage")
                    || out.ends_with("p001-stage-pick-scratch")
                    || out.ends_with("p001-stage-pick")
                    || out.ends_with("p001-stage-project-scratch")
                    || out.ends_with("p001-stage-project")
                    || out.ends_with("p001-stage-project-r2-scratch")
                    || out.ends_with("p001-stage-project-r2")
                    || out.ends_with("p001-record-scratch")
                    || out.ends_with("p001-record")
                    || out.ends_with("p001-record-r2-scratch")
                    || out.ends_with("p001-record-r2")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-stage-record-scratch");
                }
                protect_stage_record_out(&mut out);
                let rec = project_file.unwrap_or_else(|| out.join("stage-recording.json"));
                view_stage::run(view_stage::StageViewOptions {
                    out,
                    capture,
                    pick: false,
                    project: false,
                    project_r2: false,
                    record: true,
                    record_file: rec,
                    project_file: PathBuf::new(),
                })
            } else if stage_project_r2_mode {
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-adjust-scratch")
                    || out.ends_with("p001-view-adjust")
                    || out.ends_with("p001-view-play-scratch")
                    || out.ends_with("p001-view-play")
                    || out.ends_with("p001-view-switch-scratch")
                    || out.ends_with("p001-view-switch")
                    || out.ends_with("p001-view-project-scratch")
                    || out.ends_with("p001-view-project")
                    || out.ends_with("p001-view-project-r2-scratch")
                    || out.ends_with("p001-view-project-r2")
                    || out.ends_with("p001-view-visibility-scratch")
                    || out.ends_with("p001-view-visibility")
                    || out.ends_with("p001-view-morph-scratch")
                    || out.ends_with("p001-view-body-scratch")
                    || out.ends_with("p001-view-textures-scratch")
                    || out.ends_with("p001-view-bust-scratch")
                    || out.ends_with("p001-view-import-scratch")
                    || out.ends_with("p001-view-browser-scratch")
                    || out.ends_with("p001-view-morph")
                    || out.ends_with("p001-view-body")
                    || out.ends_with("p001-view-textures")
                    || out.ends_with("p001-view-bust")
                    || out.ends_with("p001-view-import")
                    || out.ends_with("p001-view-browser")
                    || out.ends_with("p003-shape-proxies")
                    || out.ends_with("p003-shape-proxies-scratch")
                    || out.ends_with("p003-shape-soft")
                    || out.ends_with("p003-shape-soft-scratch")
                    || out.ends_with("p004-props")
                    || out.ends_with("p004-props-scratch")
                    || out.ends_with("p005-writeback")
                    || out.ends_with("p005-writeback-scratch")
                    || out.ends_with("p005-timeline")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                    || out.ends_with("p001-view-pick-scratch")
                    || out.ends_with("p001-view-pick")
                    || out.ends_with("p001-stage-scratch")
                    || out.ends_with("p001-stage")
                    || out.ends_with("p001-stage-pick-scratch")
                    || out.ends_with("p001-stage-pick")
                    || out.ends_with("p001-stage-project-scratch")
                    || out.ends_with("p001-stage-project")
                    || out.ends_with("p001-record-scratch")
                    || out.ends_with("p001-record")
                    || out.ends_with("p001-record-r2-scratch")
                    || out.ends_with("p001-record-r2")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-stage-project-r2-scratch");
                }
                protect_stage_project_r2_out(&mut out);
                let project = project_file.unwrap_or_else(|| out.join("stage-project.json"));
                view_stage::run(view_stage::StageViewOptions {
                    out,
                    capture,
                    pick: false,
                    project: true,
                    project_r2: true,
                    record: false,
                record_file: PathBuf::new(),
                project_file: project,
                })
            } else if stage_project_mode {
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-adjust-scratch")
                    || out.ends_with("p001-view-adjust")
                    || out.ends_with("p001-view-play-scratch")
                    || out.ends_with("p001-view-play")
                    || out.ends_with("p001-view-switch-scratch")
                    || out.ends_with("p001-view-switch")
                    || out.ends_with("p001-view-project-scratch")
                    || out.ends_with("p001-view-project")
                    || out.ends_with("p001-view-project-r2-scratch")
                    || out.ends_with("p001-view-project-r2")
                    || out.ends_with("p001-view-visibility-scratch")
                    || out.ends_with("p001-view-visibility")
                    || out.ends_with("p001-view-morph-scratch")
                    || out.ends_with("p001-view-body-scratch")
                    || out.ends_with("p001-view-textures-scratch")
                    || out.ends_with("p001-view-bust-scratch")
                    || out.ends_with("p001-view-import-scratch")
                    || out.ends_with("p001-view-browser-scratch")
                    || out.ends_with("p001-view-morph")
                    || out.ends_with("p001-view-body")
                    || out.ends_with("p001-view-textures")
                    || out.ends_with("p001-view-bust")
                    || out.ends_with("p001-view-import")
                    || out.ends_with("p001-view-browser")
                    || out.ends_with("p003-shape-proxies")
                    || out.ends_with("p003-shape-proxies-scratch")
                    || out.ends_with("p003-shape-soft")
                    || out.ends_with("p003-shape-soft-scratch")
                    || out.ends_with("p004-props")
                    || out.ends_with("p004-props-scratch")
                    || out.ends_with("p005-writeback")
                    || out.ends_with("p005-writeback-scratch")
                    || out.ends_with("p005-timeline")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                    || out.ends_with("p001-view-pick-scratch")
                    || out.ends_with("p001-view-pick")
                    || out.ends_with("p001-stage-scratch")
                    || out.ends_with("p001-stage")
                    || out.ends_with("p001-stage-pick-scratch")
                    || out.ends_with("p001-stage-pick")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-stage-project-scratch");
                }
                protect_stage_project_out(&mut out);
                let project = project_file.unwrap_or_else(|| out.join("stage-project.json"));
                view_stage::run(view_stage::StageViewOptions {
                    out,
                    capture,
                    pick: false,
                    project: true,
                    project_r2: false,
                    record: false,
                record_file: PathBuf::new(),
                project_file: project,
                })
            } else if stage_pick_mode {
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-adjust-scratch")
                    || out.ends_with("p001-view-adjust")
                    || out.ends_with("p001-view-play-scratch")
                    || out.ends_with("p001-view-play")
                    || out.ends_with("p001-view-switch-scratch")
                    || out.ends_with("p001-view-switch")
                    || out.ends_with("p001-view-project-scratch")
                    || out.ends_with("p001-view-project")
                    || out.ends_with("p001-view-project-r2-scratch")
                    || out.ends_with("p001-view-project-r2")
                    || out.ends_with("p001-view-visibility-scratch")
                    || out.ends_with("p001-view-visibility")
                    || out.ends_with("p001-view-morph-scratch")
                    || out.ends_with("p001-view-body-scratch")
                    || out.ends_with("p001-view-textures-scratch")
                    || out.ends_with("p001-view-bust-scratch")
                    || out.ends_with("p001-view-import-scratch")
                    || out.ends_with("p001-view-browser-scratch")
                    || out.ends_with("p001-view-morph")
                    || out.ends_with("p001-view-body")
                    || out.ends_with("p001-view-textures")
                    || out.ends_with("p001-view-bust")
                    || out.ends_with("p001-view-import")
                    || out.ends_with("p001-view-browser")
                    || out.ends_with("p003-shape-proxies")
                    || out.ends_with("p003-shape-proxies-scratch")
                    || out.ends_with("p003-shape-soft")
                    || out.ends_with("p003-shape-soft-scratch")
                    || out.ends_with("p004-props")
                    || out.ends_with("p004-props-scratch")
                    || out.ends_with("p005-writeback")
                    || out.ends_with("p005-writeback-scratch")
                    || out.ends_with("p005-timeline")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                    || out.ends_with("p001-view-pick-scratch")
                    || out.ends_with("p001-view-pick")
                    || out.ends_with("p001-stage-scratch")
                    || out.ends_with("p001-stage")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-stage-pick-scratch");
                }
                protect_stage_pick_out(&mut out);
                view_stage::run(view_stage::StageViewOptions { out, capture, pick: true, project: false, project_r2: false, record: false, record_file: PathBuf::new(), project_file: PathBuf::new() })
            } else if stage_mode {
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-adjust-scratch")
                    || out.ends_with("p001-view-adjust")
                    || out.ends_with("p001-view-play-scratch")
                    || out.ends_with("p001-view-play")
                    || out.ends_with("p001-view-switch-scratch")
                    || out.ends_with("p001-view-switch")
                    || out.ends_with("p001-view-project-scratch")
                    || out.ends_with("p001-view-project")
                    || out.ends_with("p001-view-project-r2-scratch")
                    || out.ends_with("p001-view-project-r2")
                    || out.ends_with("p001-view-visibility-scratch")
                    || out.ends_with("p001-view-visibility")
                    || out.ends_with("p001-view-morph-scratch")
                    || out.ends_with("p001-view-body-scratch")
                    || out.ends_with("p001-view-textures-scratch")
                    || out.ends_with("p001-view-bust-scratch")
                    || out.ends_with("p001-view-import-scratch")
                    || out.ends_with("p001-view-browser-scratch")
                    || out.ends_with("p001-view-morph")
                    || out.ends_with("p001-view-body")
                    || out.ends_with("p001-view-textures")
                    || out.ends_with("p001-view-bust")
                    || out.ends_with("p001-view-import")
                    || out.ends_with("p001-view-browser")
                    || out.ends_with("p003-shape-proxies")
                    || out.ends_with("p003-shape-proxies-scratch")
                    || out.ends_with("p003-shape-soft")
                    || out.ends_with("p003-shape-soft-scratch")
                    || out.ends_with("p004-props")
                    || out.ends_with("p004-props-scratch")
                    || out.ends_with("p005-writeback")
                    || out.ends_with("p005-writeback-scratch")
                    || out.ends_with("p005-timeline")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                    || out.ends_with("p001-view-pick-scratch")
                    || out.ends_with("p001-view-pick")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-stage-scratch");
                }
                protect_stage_out(&mut out);
                view_stage::run(view_stage::StageViewOptions { out, capture, pick: false, project: false, project_r2: false, record: false, record_file: PathBuf::new(), project_file: PathBuf::new() })
            } else if project_r2 {
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-adjust-scratch")
                    || out.ends_with("p001-view-adjust")
                    || out.ends_with("p001-view-play-scratch")
                    || out.ends_with("p001-view-play")
                    || out.ends_with("p001-view-switch-scratch")
                    || out.ends_with("p001-view-switch")
                    || out.ends_with("p001-view-project-scratch")
                    || out.ends_with("p001-view-project")
                    || out.ends_with("p001-view-visibility-scratch")
                    || out.ends_with("p001-view-visibility")
                    || out.ends_with("p001-view-morph-scratch")
                    || out.ends_with("p001-view-body-scratch")
                    || out.ends_with("p001-view-textures-scratch")
                    || out.ends_with("p001-view-bust-scratch")
                    || out.ends_with("p001-view-import-scratch")
                    || out.ends_with("p001-view-browser-scratch")
                    || out.ends_with("p001-view-morph")
                    || out.ends_with("p001-view-body")
                    || out.ends_with("p001-view-textures")
                    || out.ends_with("p001-view-bust")
                    || out.ends_with("p001-view-import")
                    || out.ends_with("p001-view-browser")
                    || out.ends_with("p003-shape-proxies")
                    || out.ends_with("p003-shape-proxies-scratch")
                    || out.ends_with("p003-shape-soft")
                    || out.ends_with("p003-shape-soft-scratch")
                    || out.ends_with("p004-props")
                    || out.ends_with("p004-props-scratch")
                    || out.ends_with("p005-writeback")
                    || out.ends_with("p005-writeback-scratch")
                    || out.ends_with("p005-timeline")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                    || out.ends_with("p001-view-pick-scratch")
                    || out.ends_with("p001-view-pick")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-view-project-r2-scratch");
                }
                protect_project_r2_out(&mut out);
                let project = project_file.unwrap_or_else(|| out.join("project.json"));
                view_project::run(view_project::ProjectViewOptions {
                    out,
                    project,
                    capture,
                    r2: true,
                })
            } else if project_mode {
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-adjust-scratch")
                    || out.ends_with("p001-view-adjust")
                    || out.ends_with("p001-view-play-scratch")
                    || out.ends_with("p001-view-play")
                    || out.ends_with("p001-view-switch-scratch")
                    || out.ends_with("p001-view-switch")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-view-project-scratch");
                }
                protect_project_out(&mut out);
                let project = project_file.unwrap_or_else(|| out.join("project.json"));
                view_project::run(view_project::ProjectViewOptions {
                    out,
                    project,
                    capture,
                    r2: false,
                })
            } else if pick_mode {
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-adjust-scratch")
                    || out.ends_with("p001-view-adjust")
                    || out.ends_with("p001-view-play-scratch")
                    || out.ends_with("p001-view-play")
                    || out.ends_with("p001-view-switch-scratch")
                    || out.ends_with("p001-view-switch")
                    || out.ends_with("p001-view-project-scratch")
                    || out.ends_with("p001-view-project")
                    || out.ends_with("p001-view-visibility-scratch")
                    || out.ends_with("p001-view-visibility")
                    || out.ends_with("p001-view-morph-scratch")
                    || out.ends_with("p001-view-body-scratch")
                    || out.ends_with("p001-view-textures-scratch")
                    || out.ends_with("p001-view-bust-scratch")
                    || out.ends_with("p001-view-import-scratch")
                    || out.ends_with("p001-view-browser-scratch")
                    || out.ends_with("p001-view-morph")
                    || out.ends_with("p001-view-body")
                    || out.ends_with("p001-view-textures")
                    || out.ends_with("p001-view-bust")
                    || out.ends_with("p001-view-import")
                    || out.ends_with("p001-view-browser")
                    || out.ends_with("p003-shape-proxies")
                    || out.ends_with("p003-shape-proxies-scratch")
                    || out.ends_with("p003-shape-soft")
                    || out.ends_with("p003-shape-soft-scratch")
                    || out.ends_with("p004-props")
                    || out.ends_with("p004-props-scratch")
                    || out.ends_with("p005-writeback")
                    || out.ends_with("p005-writeback-scratch")
                    || out.ends_with("p005-timeline")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-view-pick-scratch");
                }
                protect_pick_out(&mut out);
                view_pick::run(view_pick::PickViewOptions {
                    asset,
                    out,
                    capture,
                })
            } else if morph_mode {
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-adjust-scratch")
                    || out.ends_with("p001-view-adjust")
                    || out.ends_with("p001-view-play-scratch")
                    || out.ends_with("p001-view-play")
                    || out.ends_with("p001-view-switch-scratch")
                    || out.ends_with("p001-view-switch")
                    || out.ends_with("p001-view-project-scratch")
                    || out.ends_with("p001-view-project")
                    || out.ends_with("p001-view-visibility-scratch")
                    || out.ends_with("p001-view-visibility")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-view-morph-scratch");
                }
                protect_morph_out(&mut out);
                view_morph::run(view_morph::MorphViewOptions {
                    asset,
                    out,
                    capture,
                    morph: morph_name,
                })
            } else if lights_mode {
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-adjust-scratch")
                    || out.ends_with("p001-view-adjust")
                    || out.ends_with("p001-view-play-scratch")
                    || out.ends_with("p001-view-play")
                    || out.ends_with("p001-view-switch-scratch")
                    || out.ends_with("p001-view-switch")
                    || out.ends_with("p001-view-project-scratch")
                    || out.ends_with("p001-view-project")
                    || out.ends_with("p001-view-project-r2-scratch")
                    || out.ends_with("p001-view-project-r2")
                    || out.ends_with("p001-view-visibility-scratch")
                    || out.ends_with("p001-view-visibility")
                    || out.ends_with("p001-view-morph-scratch")
                    || out.ends_with("p001-view-body-scratch")
                    || out.ends_with("p001-view-textures-scratch")
                    || out.ends_with("p001-view-bust-scratch")
                    || out.ends_with("p001-view-import-scratch")
                    || out.ends_with("p001-view-browser-scratch")
                    || out.ends_with("p001-view-morph")
                    || out.ends_with("p001-view-body")
                    || out.ends_with("p001-view-textures")
                    || out.ends_with("p001-view-bust")
                    || out.ends_with("p001-view-import")
                    || out.ends_with("p001-view-browser")
                    || out.ends_with("p003-shape-proxies")
                    || out.ends_with("p003-shape-proxies-scratch")
                    || out.ends_with("p003-shape-soft")
                    || out.ends_with("p003-shape-soft-scratch")
                    || out.ends_with("p004-props")
                    || out.ends_with("p004-props-scratch")
                    || out.ends_with("p005-writeback")
                    || out.ends_with("p005-writeback-scratch")
                    || out.ends_with("p005-timeline")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                    || out.ends_with("p001-view-pick-scratch")
                    || out.ends_with("p001-view-pick")
                    || out.ends_with("p001-stage-scratch")
                    || out.ends_with("p001-stage")
                    || out.ends_with("p001-stage-pick-scratch")
                    || out.ends_with("p001-stage-pick")
                    || out.ends_with("p001-stage-project-scratch")
                    || out.ends_with("p001-stage-project")
                    || out.ends_with("p001-stage-project-r2-scratch")
                    || out.ends_with("p001-stage-project-r2")
                    || out.ends_with("p001-stage-record-scratch")
                    || out.ends_with("p001-stage-record")
                    || out.ends_with("p001-record-scratch")
                    || out.ends_with("p001-record")
                    || out.ends_with("p001-record-r2-scratch")
                    || out.ends_with("p001-record-r2")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-view-lights-scratch");
                }
                protect_lights_out(&mut out);
                view_lights::run(view_lights::LightsViewOptions { asset, out, capture })
            } else if bust_mode {
                if !asset_set {
                    asset = default_body_asset();
                }
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-body")
                    || out.ends_with("p001-view-body-scratch")
                    || out.ends_with("p001-view-textures")
                    || out.ends_with("p001-view-bust")
                    || out.ends_with("p001-view-import")
                    || out.ends_with("p001-view-browser")
                    || out.ends_with("p003-shape-proxies")
                    || out.ends_with("p003-shape-proxies-scratch")
                    || out.ends_with("p003-shape-soft")
                    || out.ends_with("p003-shape-soft-scratch")
                    || out.ends_with("p004-props")
                    || out.ends_with("p004-props-scratch")
                    || out.ends_with("p005-writeback")
                    || out.ends_with("p005-writeback-scratch")
                    || out.ends_with("p005-timeline")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                    || out.ends_with("p001-view-textures-scratch")
                    || out.ends_with("p001-view-bust-scratch")
                    || out.ends_with("p001-view-import-scratch")
                    || out.ends_with("p001-view-browser-scratch")
                    || out.ends_with("p001-view-play")
                    || out.ends_with("p001-view-play-scratch")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-view-bust-scratch");
                }
                protect_bust_out(&mut out);
                view_bust::run(view_bust::BustViewOptions {
                    asset,
                    out,
                    capture,
                })
            } else if import_mode {
                if !asset_set {
                    asset = view_import::default_fbx_source();
                }
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-body")
                    || out.ends_with("p001-view-body-scratch")
                    || out.ends_with("p001-view-textures")
                    || out.ends_with("p001-view-textures-scratch")
                    || out.ends_with("p001-view-bust")
                    || out.ends_with("p001-view-import")
                    || out.ends_with("p001-view-browser")
                    || out.ends_with("p003-shape-proxies")
                    || out.ends_with("p003-shape-proxies-scratch")
                    || out.ends_with("p003-shape-soft")
                    || out.ends_with("p003-shape-soft-scratch")
                    || out.ends_with("p004-props")
                    || out.ends_with("p004-props-scratch")
                    || out.ends_with("p005-writeback")
                    || out.ends_with("p005-writeback-scratch")
                    || out.ends_with("p005-timeline")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                    || out.ends_with("p001-view-bust-scratch")
                    || out.ends_with("p001-view-import-scratch")
                    || out.ends_with("p001-view-browser-scratch")
                    || out.ends_with("p001-view-import")
                    || out.ends_with("p001-view-browser")
                    || out.ends_with("p003-shape-proxies")
                    || out.ends_with("p003-shape-proxies-scratch")
                    || out.ends_with("p003-shape-soft")
                    || out.ends_with("p003-shape-soft-scratch")
                    || out.ends_with("p004-props")
                    || out.ends_with("p004-props-scratch")
                    || out.ends_with("p005-writeback")
                    || out.ends_with("p005-writeback-scratch")
                    || out.ends_with("p005-timeline")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                    || out.ends_with("p001-view-play")
                    || out.ends_with("p001-view-play-scratch")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-view-import-scratch");
                }
                protect_import_out(&mut out);
                view_import::run(view_import::ImportViewOptions {
                    asset,
                    out,
                    capture,
                    shot_only: None,
                    wave_peak: false,
                    force_convert: false,
                })
            } else if browser_mode {
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-import")
                    || out.ends_with("p001-view-import-scratch")
                    || out.ends_with("p001-view-browser-scratch")
                    || out.ends_with("p001-view-browser")
                    || out.ends_with("p003-shape-proxies")
                    || out.ends_with("p003-shape-proxies-scratch")
                    || out.ends_with("p003-shape-soft")
                    || out.ends_with("p003-shape-soft-scratch")
                    || out.ends_with("p004-props")
                    || out.ends_with("p004-props-scratch")
                    || out.ends_with("p005-writeback")
                    || out.ends_with("p005-writeback-scratch")
                    || out.ends_with("p005-timeline")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                    || out.ends_with("p001-view-bust")
                    || out.ends_with("p001-view-bust-scratch")
                    || out.ends_with("p001-view-play")
                    || out.ends_with("p001-view-play-scratch")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-view-browser-scratch");
                }
                protect_browser_out(&mut out);
                view_browser::run(view_browser::BrowserViewOptions { out, capture })
            } else if shape_proxies_mode {
                if !asset_set {
                    asset = default_body_asset();
                }
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p003-shape-proxies-scratch")
                    || out.ends_with("p003-shape-soft")
                    || out.ends_with("p003-shape-soft-scratch")
                    || out.ends_with("p004-props")
                    || out.ends_with("p004-props-scratch")
                    || out.ends_with("p005-writeback")
                    || out.ends_with("p005-writeback-scratch")
                    || out.ends_with("p005-timeline")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p003-shape-proxies-scratch");
                }
                protect_shape_proxies_out(&mut out);
                view_shape_proxies::run(view_shape_proxies::ShapeProxiesViewOptions {
                    asset,
                    out,
                    capture,
                })
            } else if shape_soft_mode {
                if !asset_set {
                    asset = default_body_asset();
                }
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p003-shape-soft-scratch")
                    || out.ends_with("p004-props")
                    || out.ends_with("p004-props-scratch")
                    || out.ends_with("p005-writeback")
                    || out.ends_with("p005-writeback-scratch")
                    || out.ends_with("p005-timeline")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p003-shape-soft-scratch");
                }
                protect_shape_soft_out(&mut out);
                view_shape_soft::run(view_shape_soft::ShapeSoftViewOptions {
                    asset,
                    out,
                    capture,
                })
            } else if props_mode {
                if !asset_set {
                    asset = default_asset();
                }
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p004-props-scratch")
                    || out.ends_with("p005-writeback")
                    || out.ends_with("p005-writeback-scratch")
                    || out.ends_with("p005-timeline")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p004-props-scratch");
                }
                protect_props_out(&mut out);
                view_props::run(view_props::PropsViewOptions {
                    asset,
                    out,
                    capture,
                })
            } else if writeback_mode {
                if !asset_set {
                    asset = default_writeback_asset();
                }
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p005-writeback-scratch")
                    || out.ends_with("p005-timeline")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p005-writeback-scratch");
                }
                protect_writeback_out(&mut out);
                view_writeback::run(view_writeback::WritebackViewOptions {
                    asset,
                    out,
                    clip: clip_name,
                    capture,
                })
            } else if timeline_mode {
                if !asset_set {
                    asset = default_asset();
                }
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p005-timeline-scratch");
                }
                protect_timeline_out(&mut out);
                view_timeline::run(view_timeline::TimelineViewOptions {
                    asset,
                    out,
                    clip: clip_name,
                    capture,
                })
            } else if blend_mode {
                if !asset_set {
                    asset = default_asset();
                }
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p005-blend-scratch");
                }
                protect_blend_out(&mut out);
                view_blend::run(view_blend::BlendViewOptions {
                    asset,
                    out,
                    capture,
                })
            } else if events_mode {
                if !asset_set {
                    asset = default_asset();
                }
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p005-events-scratch");
                }
                protect_events_out(&mut out);
                view_events::run(view_events::EventsViewOptions {
                    asset,
                    out,
                    clip: clip_name,
                    capture,
                })
            } else if face_refit_mode {
                if !asset_set {
                    asset = default_face_shapes_asset();
                }
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-view-face-refit-r2-scratch");
                }
                protect_face_refit_out(&mut out);
                view_face_refit::run(view_face_refit::FaceRefitViewOptions {
                    asset,
                    out,
                    capture,
                })
            } else if body_mode {
                if !asset_set {
                    asset = default_body_asset();
                }
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-adjust-scratch")
                    || out.ends_with("p001-view-adjust")
                    || out.ends_with("p001-view-play-scratch")
                    || out.ends_with("p001-view-play")
                    || out.ends_with("p001-view-switch-scratch")
                    || out.ends_with("p001-view-switch")
                    || out.ends_with("p001-view-project-scratch")
                    || out.ends_with("p001-view-project")
                    || out.ends_with("p001-view-project-r2-scratch")
                    || out.ends_with("p001-view-project-r2")
                    || out.ends_with("p001-view-visibility-scratch")
                    || out.ends_with("p001-view-visibility")
                    || out.ends_with("p001-view-morph-scratch")
                    || out.ends_with("p001-view-body-scratch")
                    || out.ends_with("p001-view-textures-scratch")
                    || out.ends_with("p001-view-bust-scratch")
                    || out.ends_with("p001-view-import-scratch")
                    || out.ends_with("p001-view-browser-scratch")
                    || out.ends_with("p001-view-morph")
                    || out.ends_with("p001-view-body")
                    || out.ends_with("p001-view-textures")
                    || out.ends_with("p001-view-bust")
                    || out.ends_with("p001-view-import")
                    || out.ends_with("p001-view-browser")
                    || out.ends_with("p003-shape-proxies")
                    || out.ends_with("p003-shape-proxies-scratch")
                    || out.ends_with("p003-shape-soft")
                    || out.ends_with("p003-shape-soft-scratch")
                    || out.ends_with("p004-props")
                    || out.ends_with("p004-props-scratch")
                    || out.ends_with("p005-writeback")
                    || out.ends_with("p005-writeback-scratch")
                    || out.ends_with("p005-timeline")
                    || out.ends_with("p005-timeline-scratch")
                    || out.ends_with("p005-blend")
                    || out.ends_with("p005-blend-scratch")
                    || out.ends_with("p005-events")
                    || out.ends_with("p005-events-scratch")
                    || out.ends_with("p001-view-face-refit")
                    || out.ends_with("p001-view-face-refit-scratch")
                    || out.ends_with("p001-view-face-refit-r2")
                    || out.ends_with("p001-view-face-refit-r2-scratch")
                    || out.ends_with("p001-view-pick-scratch")
                    || out.ends_with("p001-view-pick")
                    || out.ends_with("p001-view-lights-scratch")
                    || out.ends_with("p001-view-lights")
                    || out.ends_with("p001-stage-scratch")
                    || out.ends_with("p001-stage")
                    || out.ends_with("p001-stage-pick-scratch")
                    || out.ends_with("p001-stage-pick")
                    || out.ends_with("p001-stage-project-scratch")
                    || out.ends_with("p001-stage-project")
                    || out.ends_with("p001-stage-project-r2-scratch")
                    || out.ends_with("p001-stage-project-r2")
                    || out.ends_with("p001-stage-record-scratch")
                    || out.ends_with("p001-stage-record")
                    || out.ends_with("p001-record-scratch")
                    || out.ends_with("p001-record")
                    || out.ends_with("p001-record-r2-scratch")
                    || out.ends_with("p001-record-r2")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-view-body-scratch");
                }
                protect_body_out(&mut out);
                view_body::run(view_body::BodyViewOptions {
                    asset,
                    out,
                    capture,
                    shape: morph_name,
                })
            } else if visibility_mode {
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-adjust-scratch")
                    || out.ends_with("p001-view-adjust")
                    || out.ends_with("p001-view-play-scratch")
                    || out.ends_with("p001-view-play")
                    || out.ends_with("p001-view-switch-scratch")
                    || out.ends_with("p001-view-switch")
                    || out.ends_with("p001-view-project-scratch")
                    || out.ends_with("p001-view-project")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-view-visibility-scratch");
                }
                protect_visibility_out(&mut out);
                view_visibility::run(view_visibility::VisibilityViewOptions {
                    asset,
                    out,
                    capture,
                    part: vis_part,
                })
            } else if switch_chars {
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-adjust-scratch")
                    || out.ends_with("p001-view-adjust")
                    || out.ends_with("p001-view-play-scratch")
                    || out.ends_with("p001-view-play")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-view-switch-scratch");
                }
                protect_switch_out(&mut out);
                view_switch::run(view_switch::SwitchViewOptions { out, capture })
            } else if play {
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                    || out.ends_with("p001-view-adjust-scratch")
                    || out.ends_with("p001-view-adjust")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-view-play-scratch");
                }
                protect_play_out(&mut out);
                view_play::run(view_play::PlayViewOptions {
                    asset,
                    out,
                    clip: clip_name,
                    capture,
                })
            } else if edit {
                if out.ends_with("p001-view-scratch")
                    || out.ends_with("p001-view")
                    || out.ends_with("p001-view-live-scratch")
                    || out.ends_with("p001-view-live")
                {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-view-adjust-scratch");
                }
                protect_adjust_out(&mut out);
                view_adjust::run(view_adjust::AdjustViewOptions {
                    asset,
                    out,
                    bone: bone_name,
                    capture,
                })
            } else if live {
                // Live window stills must not default into the accepted p001-view folder
                // or the first-slice scratch if the user didn't pass --out.
                if out.ends_with("p001-view-scratch") || out.ends_with("p001-view") {
                    out = PathBuf::from("/workspace/character-platform-preview-p001-view-live-scratch");
                }
                view_live::run(view_live::LiveViewOptions {
                    asset,
                    out,
                    pose,
                    capture,
                })
            } else {
                view::run(view::ViewRunOptions {
                    asset,
                    out,
                    render,
                })
            }
        }
        "interactive" => {
            let mut out = None;
            let mut asset = default_asset();
            let mut hz = 120u32;
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--out" => out = Some(PathBuf::from(args.next().context("--out needs a path")?)),
                    "--asset" => asset = PathBuf::from(args.next().context("--asset needs a path")?),
                    "--hz" => {
                        hz = args
                            .next()
                            .context("--hz needs a number")?
                            .parse()
                            .context("invalid --hz")?;
                    }
                    "-h" | "--help" => {
                        print_help();
                        return Ok(());
                    }
                    other => bail!("unknown argument: {other}"),
                }
            }
            interactive::run(interactive::InteractiveOptions { asset, out, hz })
        }
        "-h" | "--help" | "help" => {
            print_help();
            Ok(())
        }
        other => bail!("unknown command '{other}'. Try: character-desktop p001 | mouse | anim | vita | soft | cloth | hair | bust | l3 | l3-r2 | view | view-live | view-adjust | view-play | view-switch | view-project | view-project-r2 | view-stage | view-stage-pick | view-stage-project | view-stage-project-r2 | view-stage-record | view-record | view-record-r2 | view-visibility | view-lights | view-body | view-textures | view-bust | view-morph | view-pick | interactive"),
    }
}

fn default_vita_asset() -> PathBuf {
    let candidates = [
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/samples/Vita.vrm"),
        PathBuf::from("data/samples/Vita.vrm"),
    ];
    for c in candidates {
        if c.exists() {
            return c;
        }
    }
    PathBuf::from("data/samples/Vita.vrm")
}

fn default_asset() -> PathBuf {
    let candidates = [
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/samples/MPFB2-Adult.glb"),
        PathBuf::from("data/samples/MPFB2-Adult.glb"),
    ];
    for c in candidates {
        if c.exists() {
            return c;
        }
    }
    PathBuf::from("data/samples/MPFB2-Adult.glb")
}

fn default_body_asset() -> PathBuf {
    let candidates = [
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/generated/MPFB2-Adult-body-shapes.glb"),
        PathBuf::from("data/generated/MPFB2-Adult-body-shapes.glb"),
    ];
    for c in candidates {
        if c.exists() {
            return c;
        }
    }
    PathBuf::from("data/generated/MPFB2-Adult-body-shapes.glb")
}

fn default_face_shapes_asset() -> PathBuf {
    let candidates = [
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/generated/MPFB2-Adult-face-shapes.glb"),
        PathBuf::from("data/generated/MPFB2-Adult-face-shapes.glb"),
    ];
    for c in candidates {
        if c.exists() {
            return c;
        }
    }
    PathBuf::from("data/generated/MPFB2-Adult-face-shapes.glb")
}

fn default_writeback_asset() -> PathBuf {
    let candidates = [
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/generated/MPFB2-Adult-arm-wave.glb"),
        PathBuf::from("data/generated/MPFB2-Adult-arm-wave.glb"),
    ];
    for c in candidates {
        if c.exists() {
            return c;
        }
    }
    PathBuf::from("data/generated/MPFB2-Adult-arm-wave.glb")
}







fn protect_record_r2_out(out: &mut PathBuf) {
    // Never default-overwrite accepted preview, project, stage, anim, or first-slice record folders.
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view"
        | "p001-view-live"
        | "p001-view-adjust"
        | "p001-view-play"
        | "p001-view-switch"
        | "p001-view-project"
        | "p001-view-project-r2"
        | "p001-view-visibility"
        | "p001-view-morph"
        | "p001-view-body" | "p001-view-textures" | "p001-view-bust" | "p001-view-import" | "p001-view-browser"
        | "p001-view-pick"
        | "p001-stage"
        | "p001-stage-pick"
        | "p001-stage-project"
        | "p001-record"
        | "p001-anim"
        | "p001-anim-r2"
        | "p001-vita"
        | "p001-hz240"
        | "p001-mouse"
        | "p001-r2"
        | "p001-r2-hz240"
        | "p001-r3"
        | "p001"
        | "p002-bust-vita"
        | "p002-cloth-vita"
        | "p002-cloth-vita-r2"
        | "p002-hair-vita"
        | "p002-soft"
        | "p002-soft-r2"
        | "p002-soft-r3"
        | "p002-vita-l3"
        | "p002-vita-l3-r2"
        | "p001-view-scratch"
        | "p001-view-live-scratch"
        | "p001-view-adjust-scratch"
        | "p001-view-play-scratch"
        | "p001-view-switch-scratch"
        | "p001-view-project-scratch"
        | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch"
        | "p001-view-morph-scratch"
        | "p001-view-body-scratch" | "p001-view-textures-scratch" | "p001-view-bust-scratch" | "p001-view-import-scratch" | "p001-view-browser-scratch"
        | "p001-view-pick-scratch"
        | "p001-stage-scratch"
        | "p001-stage-pick-scratch"
        | "p001-stage-project-scratch"
        | "p001-record-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-record-r2-scratch");
        }
        _ => {}
    }
}

fn protect_record_out(out: &mut PathBuf) {
    // Never default-overwrite accepted preview, project, stage, or anim folders.
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view"
        | "p001-view-live"
        | "p001-view-adjust"
        | "p001-view-play"
        | "p001-view-switch"
        | "p001-view-project"
        | "p001-view-project-r2"
        | "p001-view-visibility"
        | "p001-view-morph"
        | "p001-view-body" | "p001-view-textures" | "p001-view-bust" | "p001-view-import" | "p001-view-browser"
        | "p001-view-pick"
        | "p001-stage"
        | "p001-stage-pick"
        | "p001-stage-project"
        | "p001-record"
        | "p001-anim"
        | "p001-anim-r2"
        | "p001-vita"
        | "p001-hz240"
        | "p001-mouse"
        | "p001-r2"
        | "p001-r2-hz240"
        | "p001-r3"
        | "p001"
        | "p002-bust-vita"
        | "p002-cloth-vita"
        | "p002-cloth-vita-r2"
        | "p002-hair-vita"
        | "p002-soft"
        | "p002-soft-r2"
        | "p002-soft-r3"
        | "p002-vita-l3"
        | "p002-vita-l3-r2"
        | "p001-view-scratch"
        | "p001-view-live-scratch"
        | "p001-view-adjust-scratch"
        | "p001-view-play-scratch"
        | "p001-view-switch-scratch"
        | "p001-view-project-scratch"
        | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch"
        | "p001-view-morph-scratch"
        | "p001-view-body-scratch" | "p001-view-textures-scratch" | "p001-view-bust-scratch" | "p001-view-import-scratch" | "p001-view-browser-scratch"
        | "p001-view-pick-scratch"
        | "p001-stage-scratch"
        | "p001-stage-pick-scratch"
        | "p001-stage-project-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-record-scratch");
        }
        _ => {}
    }
}

fn protect_pick_out(out: &mut PathBuf) {
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-visibility"
        | "p001-view-morph"
        | "p001-view-body" | "p001-view-textures" | "p001-view-bust" | "p001-view-import" | "p001-view-browser"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-visibility-scratch"
        | "p001-view-morph-scratch" | "p001-view-body-scratch" | "p001-view-textures-scratch" | "p001-view-bust-scratch" | "p001-view-import-scratch" | "p001-view-browser-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-view-pick-scratch");
        }
        _ => {}
    }
}

fn protect_morph_out(out: &mut PathBuf) {
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-visibility"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-visibility-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-view-morph-scratch");
        }
        _ => {}
    }
}

fn protect_visibility_out(out: &mut PathBuf) {
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project"
        | "p001-view-lights" | "p001-stage-record"
        | "p001-view-body" | "p001-view-textures" | "p001-view-bust" | "p001-view-import" | "p001-view-browser"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-view-visibility-scratch");
        }
        _ => {}
    }
}


fn protect_lights_out(out: &mut PathBuf) {
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-project-r2"
        | "p001-view-visibility" | "p001-view-morph" | "p001-view-pick"
        | "p001-view-body" | "p001-view-textures" | "p001-view-bust" | "p001-view-import" | "p001-view-browser"
        | "p001-stage" | "p001-stage-pick" | "p001-stage-project" | "p001-stage-project-r2"
        | "p001-stage-record" | "p001-record" | "p001-record-r2"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch" | "p001-view-morph-scratch"
        | "p001-view-body-scratch" | "p001-view-textures-scratch" | "p001-view-bust-scratch" | "p001-view-import-scratch" | "p001-view-browser-scratch"
        | "p001-view-pick-scratch" | "p001-stage-scratch" | "p001-stage-pick-scratch"
        | "p001-stage-project-scratch" | "p001-stage-project-r2-scratch"
        | "p001-stage-record-scratch" | "p001-record-scratch" | "p001-record-r2-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-view-lights-scratch");
        }
        _ => {}
    }
}


fn protect_body_out(out: &mut PathBuf) {
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-project-r2"
        | "p001-view-visibility" | "p001-view-morph" | "p001-view-pick"
        | "p001-view-lights" | "p001-stage" | "p001-stage-pick" | "p001-stage-project"
        | "p001-stage-project-r2" | "p001-stage-record" | "p001-record" | "p001-record-r2"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch" | "p001-view-morph-scratch"
        | "p001-view-pick-scratch" | "p001-view-lights-scratch"
        | "p001-stage-scratch" | "p001-stage-pick-scratch"
        | "p001-stage-project-scratch" | "p001-stage-project-r2-scratch"
        | "p001-stage-record-scratch" | "p001-record-scratch" | "p001-record-r2-scratch"
        | "p001-view-textures" | "p001-view-textures-scratch" | "p001-view-bust-scratch" | "p001-view-import-scratch" | "p001-view-browser-scratch" | "p001-view-bust" | "p001-view-import" | "p001-view-browser"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-view-body-scratch");
        }
        _ => {}
    }
}


fn protect_textures_out(out: &mut PathBuf) {
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-project-r2"
        | "p001-view-visibility" | "p001-view-morph" | "p001-view-pick"
        | "p001-view-lights" | "p001-view-body" | "p001-stage" | "p001-stage-pick"
        | "p001-stage-project" | "p001-stage-project-r2" | "p001-stage-record"
        | "p001-record" | "p001-record-r2"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch" | "p001-view-morph-scratch"
        | "p001-view-pick-scratch" | "p001-view-lights-scratch"
        | "p001-view-body-scratch"
        | "p001-stage-scratch" | "p001-stage-pick-scratch"
        | "p001-stage-project-scratch" | "p001-stage-project-r2-scratch"
        | "p001-stage-record-scratch" | "p001-record-scratch" | "p001-record-r2-scratch" | "p001-view-bust" | "p001-view-import" | "p001-view-browser" | "p001-view-bust-scratch" | "p001-view-import-scratch" | "p001-view-browser-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-view-textures-scratch");
        }
        _ => {}
    }
}


fn protect_bust_out(out: &mut PathBuf) {
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-project-r2"
        | "p001-view-visibility" | "p001-view-morph" | "p001-view-pick"
        | "p001-view-lights" | "p001-view-body" | "p001-view-textures"
        | "p001-stage" | "p001-stage-pick" | "p001-stage-project"
        | "p001-stage-project-r2" | "p001-stage-record"
        | "p001-record" | "p001-record-r2"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch" | "p001-view-morph-scratch"
        | "p001-view-pick-scratch" | "p001-view-lights-scratch"
        | "p001-view-body-scratch" | "p001-view-textures-scratch"
        | "p001-stage-scratch" | "p001-stage-pick-scratch"
        | "p001-stage-project-scratch" | "p001-stage-project-r2-scratch"
        | "p001-stage-record-scratch" | "p001-record-scratch" | "p001-record-r2-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-view-bust-scratch");
        }
        _ => {}
    }
}

fn protect_import_out(out: &mut PathBuf) {
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-project-r2"
        | "p001-view-visibility" | "p001-view-morph" | "p001-view-pick"
        | "p001-view-lights" | "p001-view-body" | "p001-view-textures"
        | "p001-view-bust"
        | "p001-stage" | "p001-stage-pick" | "p001-stage-project"
        | "p001-stage-project-r2" | "p001-stage-record"
        | "p001-record" | "p001-record-r2"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch" | "p001-view-morph-scratch"
        | "p001-view-pick-scratch" | "p001-view-lights-scratch"
        | "p001-view-body-scratch" | "p001-view-textures-scratch"
        | "p001-view-bust-scratch"
        | "p001-stage-scratch" | "p001-stage-pick-scratch"
        | "p001-stage-project-scratch" | "p001-stage-project-r2-scratch"
        | "p001-stage-record-scratch" | "p001-record-scratch" | "p001-record-r2-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-view-import-scratch");
        }
        _ => {}
    }
}


fn protect_shape_proxies_out(out: &mut PathBuf) {
    // Redirect away from every accepted preview folder. Do not redirect the
    // official p003-shape-proxies destination itself.
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-project-r2"
        | "p001-view-visibility" | "p001-view-morph" | "p001-view-pick"
        | "p001-view-lights" | "p001-view-body" | "p001-view-textures"
        | "p001-view-bust" | "p001-view-import" | "p001-view-browser"
        | "p001-stage" | "p001-stage-pick" | "p001-stage-project"
        | "p001-stage-project-r2" | "p001-stage-record"
        | "p001-record" | "p001-record-r2"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch" | "p001-view-morph-scratch"
        | "p001-view-pick-scratch" | "p001-view-lights-scratch"
        | "p001-view-body-scratch" | "p001-view-textures-scratch"
        | "p001-view-bust-scratch" | "p001-view-import-scratch"
        | "p001-view-browser-scratch"
        | "p001-stage-scratch" | "p001-stage-pick-scratch"
        | "p001-stage-project-scratch" | "p001-stage-project-r2-scratch"
        | "p001-stage-record-scratch" | "p001-record-scratch" | "p001-record-r2-scratch"
        | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch" => {
            *out = PathBuf::from("/workspace/character-platform-preview-p003-shape-proxies-scratch");
        }
        _ => {}
    }
}


fn protect_shape_soft_out(out: &mut PathBuf) {
    // Redirect away from every accepted preview folder. Do not redirect the
    // official p003-shape-soft destination itself.
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-project-r2"
        | "p001-view-visibility" | "p001-view-morph" | "p001-view-pick"
        | "p001-view-lights" | "p001-view-body" | "p001-view-textures"
        | "p001-view-bust" | "p001-view-import" | "p001-view-browser"
        | "p001-stage" | "p001-stage-pick" | "p001-stage-project"
        | "p001-stage-project-r2" | "p001-stage-record"
        | "p001-record" | "p001-record-r2"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch" | "p001-view-morph-scratch"
        | "p001-view-pick-scratch" | "p001-view-lights-scratch"
        | "p001-view-body-scratch" | "p001-view-textures-scratch"
        | "p001-view-bust-scratch" | "p001-view-import-scratch"
        | "p001-view-browser-scratch"
        | "p001-stage-scratch" | "p001-stage-pick-scratch"
        | "p001-stage-project-scratch" | "p001-stage-project-r2-scratch"
        | "p001-stage-record-scratch" | "p001-record-scratch" | "p001-record-r2-scratch"
        | "p002-soft" | "p002-soft-r2" | "p002-soft-r3"
        | "p002-soft-scratch" | "p002-soft-r2-scratch" | "p002-soft-r3-scratch"
        | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch" => {
            *out = PathBuf::from("/workspace/character-platform-preview-p003-shape-soft-scratch");
        }
        _ => {}
    }
}


fn protect_props_out(out: &mut PathBuf) {
    // Redirect away from every accepted preview folder. Do not redirect the
    // official p004-props destination itself.
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-project-r2"
        | "p001-view-visibility" | "p001-view-morph" | "p001-view-pick"
        | "p001-view-lights" | "p001-view-body" | "p001-view-textures"
        | "p001-view-bust" | "p001-view-import" | "p001-view-browser"
        | "p001-stage" | "p001-stage-pick" | "p001-stage-project"
        | "p001-stage-project-r2" | "p001-stage-record"
        | "p001-record" | "p001-record-r2"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch" | "p001-view-morph-scratch"
        | "p001-view-pick-scratch" | "p001-view-lights-scratch"
        | "p001-view-body-scratch" | "p001-view-textures-scratch"
        | "p001-view-bust-scratch" | "p001-view-import-scratch"
        | "p001-view-browser-scratch"
        | "p001-stage-scratch" | "p001-stage-pick-scratch"
        | "p001-stage-project-scratch" | "p001-stage-project-r2-scratch"
        | "p001-stage-record-scratch" | "p001-record-scratch" | "p001-record-r2-scratch"
        | "p002-soft" | "p002-soft-r2" | "p002-soft-r3"
        | "p002-soft-scratch" | "p002-soft-r2-scratch" | "p002-soft-r3-scratch"
        | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch" => {
            *out = PathBuf::from("/workspace/character-platform-preview-p004-props-scratch");
        }
        _ => {}
    }
}


fn protect_browser_out(out: &mut PathBuf) {
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-project-r2"
        | "p001-view-visibility" | "p001-view-morph" | "p001-view-pick"
        | "p001-view-lights" | "p001-view-body" | "p001-view-textures"
        | "p001-view-bust" | "p001-view-import"
        | "p001-stage" | "p001-stage-pick" | "p001-stage-project"
        | "p001-stage-project-r2" | "p001-stage-record"
        | "p001-record" | "p001-record-r2"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch" | "p001-view-morph-scratch"
        | "p001-view-pick-scratch" | "p001-view-lights-scratch"
        | "p001-view-body-scratch" | "p001-view-textures-scratch"
        | "p001-view-bust-scratch" | "p001-view-import-scratch"
        | "p001-stage-scratch" | "p001-stage-pick-scratch"
        | "p001-stage-project-scratch" | "p001-stage-project-r2-scratch"
        | "p001-stage-record-scratch" | "p001-record-scratch" | "p001-record-r2-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-view-browser-scratch");
        }
        _ => {}
    }
}

fn protect_stage_out(out: &mut PathBuf) {
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-project-r2"
        | "p001-view-visibility" | "p001-view-morph" | "p001-view-pick"
        | "p001-view-body" | "p001-view-textures" | "p001-view-bust" | "p001-view-import" | "p001-view-browser"
        | "p001-stage" | "p001-stage-pick" | "p001-stage-project"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch" | "p001-view-morph-scratch"
        | "p001-view-body-scratch" | "p001-view-textures-scratch" | "p001-view-bust-scratch" | "p001-view-import-scratch" | "p001-view-browser-scratch"
        | "p001-view-pick-scratch" | "p001-stage-pick-scratch" | "p001-stage-project-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-stage-scratch");
        }
        _ => {}
    }
}

fn protect_stage_pick_out(out: &mut PathBuf) {
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-project-r2"
        | "p001-view-visibility" | "p001-view-morph" | "p001-view-pick"
        | "p001-view-body" | "p001-view-textures" | "p001-view-bust" | "p001-view-import" | "p001-view-browser"
        | "p001-stage" | "p001-stage-project"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch" | "p001-view-morph-scratch"
        | "p001-view-body-scratch" | "p001-view-textures-scratch" | "p001-view-bust-scratch" | "p001-view-import-scratch" | "p001-view-browser-scratch"
        | "p001-view-pick-scratch" | "p001-stage-scratch" | "p001-stage-project-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-stage-pick-scratch");
        }
        _ => {}
    }
}

fn protect_stage_project_out(out: &mut PathBuf) {
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-project-r2"
        | "p001-view-visibility" | "p001-view-morph" | "p001-view-pick"
        | "p001-view-body" | "p001-view-textures" | "p001-view-bust" | "p001-view-import" | "p001-view-browser"
        | "p001-stage" | "p001-stage-pick" | "p001-stage-project"
        | "p001-stage-project-r2" | "p001-record" | "p001-record-r2"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch" | "p001-view-morph-scratch"
        | "p001-view-body-scratch" | "p001-view-textures-scratch" | "p001-view-bust-scratch" | "p001-view-import-scratch" | "p001-view-browser-scratch"
        | "p001-view-pick-scratch" | "p001-stage-scratch" | "p001-stage-pick-scratch"
        | "p001-record-scratch" | "p001-record-r2-scratch"
        | "p001-stage-project-r2-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-stage-project-scratch");
        }
        _ => {}
    }
}

fn protect_stage_project_r2_out(out: &mut PathBuf) {
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-project-r2"
        | "p001-view-visibility" | "p001-view-morph" | "p001-view-pick"
        | "p001-view-body" | "p001-view-textures" | "p001-view-bust" | "p001-view-import" | "p001-view-browser"
        | "p001-stage" | "p001-stage-pick" | "p001-stage-project"
        | "p001-record" | "p001-record-r2"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch" | "p001-view-morph-scratch"
        | "p001-view-body-scratch" | "p001-view-textures-scratch" | "p001-view-bust-scratch" | "p001-view-import-scratch" | "p001-view-browser-scratch"
        | "p001-view-pick-scratch" | "p001-stage-scratch" | "p001-stage-pick-scratch"
        | "p001-stage-project-scratch" | "p001-record-scratch" | "p001-record-r2-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-stage-project-r2-scratch");
        }
        _ => {}
    }
}

fn protect_stage_record_out(out: &mut PathBuf) {
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-project-r2"
        | "p001-view-visibility" | "p001-view-morph" | "p001-view-pick"
        | "p001-view-body" | "p001-view-textures" | "p001-view-bust" | "p001-view-import" | "p001-view-browser"
        | "p001-stage" | "p001-stage-pick" | "p001-stage-project" | "p001-stage-project-r2"
        | "p001-record" | "p001-record-r2"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch" | "p001-view-morph-scratch"
        | "p001-view-body-scratch" | "p001-view-textures-scratch" | "p001-view-bust-scratch" | "p001-view-import-scratch" | "p001-view-browser-scratch"
        | "p001-view-pick-scratch" | "p001-stage-scratch" | "p001-stage-pick-scratch"
        | "p001-stage-project-scratch" | "p001-stage-project-r2-scratch"
        | "p001-record-scratch" | "p001-record-r2-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-stage-record-scratch");
        }
        _ => {}
    }
}

fn protect_project_r2_out(out: &mut PathBuf) {
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-visibility"
        | "p001-view-morph" | "p001-view-pick"
        | "p001-view-body" | "p001-view-textures" | "p001-view-bust" | "p001-view-import" | "p001-view-browser"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-visibility-scratch"
        | "p001-view-morph-scratch" | "p001-view-pick-scratch" | "p001-view-body-scratch" | "p001-view-textures-scratch" | "p001-view-bust-scratch" | "p001-view-import-scratch" | "p001-view-browser-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-view-project-r2-scratch");
        }
        _ => {}
    }
}

fn protect_project_out(out: &mut PathBuf) {
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-view-project-scratch");
        }
        _ => {}
    }
}

fn protect_switch_out(out: &mut PathBuf) {
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-view-switch-scratch");
        }
        _ => {}
    }
}

fn protect_play_out(out: &mut PathBuf) {
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-view-play-scratch");
        }
        _ => {}
    }
}

fn protect_adjust_out(out: &mut PathBuf) {
    // Never default-overwrite accepted viewer folders.
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-scratch" | "p001-view-live-scratch"         | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch"
        => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-view-adjust-scratch");
        }
        _ => {}
    }
}


fn protect_writeback_out(out: &mut PathBuf) {
    // Redirect away from every accepted preview folder. Do not redirect the
    // official p005-writeback destination itself.
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-project-r2"
        | "p001-view-visibility" | "p001-view-morph" | "p001-view-pick"
        | "p001-view-lights" | "p001-view-body" | "p001-view-textures"
        | "p001-view-bust" | "p001-view-import" | "p001-view-browser"
        | "p001-stage" | "p001-stage-pick" | "p001-stage-project"
        | "p001-stage-project-r2" | "p001-stage-record"
        | "p001-record" | "p001-record-r2"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch" | "p001-view-morph-scratch"
        | "p001-view-pick-scratch" | "p001-view-lights-scratch"
        | "p001-view-body-scratch" | "p001-view-textures-scratch"
        | "p001-view-bust-scratch" | "p001-view-import-scratch"
        | "p001-view-browser-scratch"
        | "p001-stage-scratch" | "p001-stage-pick-scratch"
        | "p001-stage-project-scratch" | "p001-stage-project-r2-scratch"
        | "p001-stage-record-scratch" | "p001-record-scratch" | "p001-record-r2-scratch"
        | "p002-soft" | "p002-soft-r2" | "p002-soft-r3"
        | "p002-soft-scratch" | "p002-soft-r2-scratch" | "p002-soft-r3-scratch"
        | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch" => {
            *out = PathBuf::from("/workspace/character-platform-preview-p005-writeback-scratch");
        }
        _ => {}
    }
}


fn protect_timeline_out(out: &mut PathBuf) {
    // Redirect away from every accepted preview folder. Do not redirect the
    // official p005-timeline destination itself.
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-project-r2"
        | "p001-view-visibility" | "p001-view-morph" | "p001-view-pick"
        | "p001-view-lights" | "p001-view-body" | "p001-view-textures"
        | "p001-view-bust" | "p001-view-import" | "p001-view-browser"
        | "p001-stage" | "p001-stage-pick" | "p001-stage-project"
        | "p001-stage-project-r2" | "p001-stage-record"
        | "p001-record" | "p001-record-r2"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch" | "p001-view-morph-scratch"
        | "p001-view-pick-scratch" | "p001-view-lights-scratch"
        | "p001-view-body-scratch" | "p001-view-textures-scratch"
        | "p001-view-bust-scratch" | "p001-view-import-scratch"
        | "p001-view-browser-scratch"
        | "p001-stage-scratch" | "p001-stage-pick-scratch"
        | "p001-stage-project-scratch" | "p001-stage-project-r2-scratch"
        | "p001-stage-record-scratch" | "p001-record-scratch" | "p001-record-r2-scratch"
        | "p002-soft" | "p002-soft-r2" | "p002-soft-r3"
        | "p002-soft-scratch" | "p002-soft-r2-scratch" | "p002-soft-r3-scratch"
        | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch" => {
            *out = PathBuf::from("/workspace/character-platform-preview-p005-timeline-scratch");
        }
        _ => {}
    }
}


fn protect_blend_out(out: &mut PathBuf) {
    // Redirect away from every accepted preview folder. Do not redirect the
    // official p005-blend destination itself.
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-project-r2"
        | "p001-view-visibility" | "p001-view-morph" | "p001-view-pick"
        | "p001-view-lights" | "p001-view-body" | "p001-view-textures"
        | "p001-view-bust" | "p001-view-import" | "p001-view-browser"
        | "p001-stage" | "p001-stage-pick" | "p001-stage-project"
        | "p001-stage-project-r2" | "p001-stage-record"
        | "p001-record" | "p001-record-r2"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch" | "p001-view-morph-scratch"
        | "p001-view-pick-scratch" | "p001-view-lights-scratch"
        | "p001-view-body-scratch" | "p001-view-textures-scratch"
        | "p001-view-bust-scratch" | "p001-view-import-scratch"
        | "p001-view-browser-scratch"
        | "p001-stage-scratch" | "p001-stage-pick-scratch"
        | "p001-stage-project-scratch" | "p001-stage-project-r2-scratch"
        | "p001-stage-record-scratch" | "p001-record-scratch" | "p001-record-r2-scratch"
        | "p002-soft" | "p002-soft-r2" | "p002-soft-r3"
        | "p002-soft-scratch" | "p002-soft-r2-scratch" | "p002-soft-r3-scratch"
        | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch" => {
            *out = PathBuf::from("/workspace/character-platform-preview-p005-blend-scratch");
        }
        _ => {}
    }
}


fn protect_events_out(out: &mut PathBuf) {
    // Redirect away from every accepted preview folder. Do not redirect the
    // official p005-events destination itself.
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-project-r2"
        | "p001-view-visibility" | "p001-view-morph" | "p001-view-pick"
        | "p001-view-lights" | "p001-view-body" | "p001-view-textures"
        | "p001-view-bust" | "p001-view-import" | "p001-view-browser"
        | "p001-stage" | "p001-stage-pick" | "p001-stage-project"
        | "p001-stage-project-r2" | "p001-stage-record"
        | "p001-record" | "p001-record-r2"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch" | "p001-view-morph-scratch"
        | "p001-view-pick-scratch" | "p001-view-lights-scratch"
        | "p001-view-body-scratch" | "p001-view-textures-scratch"
        | "p001-view-bust-scratch" | "p001-view-import-scratch"
        | "p001-view-browser-scratch"
        | "p001-stage-scratch" | "p001-stage-pick-scratch"
        | "p001-stage-project-scratch" | "p001-stage-project-r2-scratch"
        | "p001-stage-record-scratch" | "p001-record-scratch" | "p001-record-r2-scratch"
        | "p002-soft" | "p002-soft-r2" | "p002-soft-r3"
        | "p002-soft-scratch" | "p002-soft-r2-scratch" | "p002-soft-r3-scratch"
        | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" | "p001-view-face-refit-r2" | "p001-view-face-refit-r2-scratch" => {
            *out = PathBuf::from("/workspace/character-platform-preview-p005-events-scratch");
        }
        _ => {}
    }
}


fn protect_face_refit_out(out: &mut PathBuf) {
    // Redirect away from every accepted preview folder, including the
    // first-cut p001-view-face-refit stills (honest record that Weight is
    // not enough). Do not redirect the official p001-view-face-refit-r2
    // destination itself. Especially never overwrite p001-view-body
    // (historical blotchy pre-texture-fix stills).
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view" | "p001-view-live" | "p001-view-adjust" | "p001-view-play"
        | "p001-view-switch" | "p001-view-project" | "p001-view-project-r2"
        | "p001-view-visibility" | "p001-view-morph" | "p001-view-pick"
        | "p001-view-lights" | "p001-view-body" | "p001-view-textures"
        | "p001-view-bust" | "p001-view-import" | "p001-view-browser"
        | "p001-stage" | "p001-stage-pick" | "p001-stage-project"
        | "p001-stage-project-r2" | "p001-stage-record"
        | "p001-record" | "p001-record-r2"
        | "p001-view-scratch" | "p001-view-live-scratch" | "p001-view-adjust-scratch"
        | "p001-view-play-scratch" | "p001-view-switch-scratch"
        | "p001-view-project-scratch" | "p001-view-project-r2-scratch"
        | "p001-view-visibility-scratch" | "p001-view-morph-scratch"
        | "p001-view-pick-scratch" | "p001-view-lights-scratch"
        | "p001-view-body-scratch" | "p001-view-textures-scratch"
        | "p001-view-bust-scratch" | "p001-view-import-scratch"
        | "p001-view-browser-scratch"
        | "p001-stage-scratch" | "p001-stage-pick-scratch"
        | "p001-stage-project-scratch" | "p001-stage-project-r2-scratch"
        | "p001-stage-record-scratch" | "p001-record-scratch" | "p001-record-r2-scratch"
        | "p002-soft" | "p002-soft-r2" | "p002-soft-r3"
        | "p002-soft-scratch" | "p002-soft-r2-scratch" | "p002-soft-r3-scratch"
        | "p003-shape-proxies" | "p003-shape-proxies-scratch"
        | "p003-shape-soft" | "p003-shape-soft-scratch"
        | "p004-props" | "p004-props-scratch"
        | "p005-writeback" | "p005-writeback-scratch"
        | "p005-timeline" | "p005-timeline-scratch"
        | "p005-blend" | "p005-blend-scratch"
        | "p005-events" | "p005-events-scratch"
        | "p001-view-face-refit" | "p001-view-face-refit-scratch" => {
            *out = PathBuf::from("/workspace/character-platform-preview-p001-view-face-refit-r2-scratch");
        }
        _ => {}
    }
}

fn protect_rain_physics_out(out: &mut PathBuf) {
    // Never overwrite accepted preview folders, including the kinematic
    // view-rain stills and the MPFB2/Vita anim-r2 hashes.
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view-rain"
        | "p001-view-rain-scratch"
        | "p001-view-rocketbox"
        | "p001-view-rocketbox-scratch"
        | "p001-view-rocketbox-physics"
        | "p001-view-rocketbox-physics-scratch"
        | "p001-view"
        | "p001-view-live"
        | "p001-anim"
        | "p001-anim-r2"
        | "p001-vita"
        | "p001"
        | "p001-mouse"
        | "p001-hz240"
        => {
            eprintln!(
                "view-rain-physics: refusing to write accepted/foreign dest {}; using scratch",
                out.display()
            );
            *out = PathBuf::from("/workspace/character-platform-preview-p001-view-rain-physics-scratch");
        }
        _ => {}
    }
}

fn protect_rocketbox_physics_out(out: &mut PathBuf) {
    // Never overwrite accepted preview folders, including the kinematic
    // view-rocketbox stills, the accepted Rain physics stills, and the
    // MPFB2/Vita anim-r2 hashes.
    let name = out.file_name().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "p001-view-rain"
        | "p001-view-rain-scratch"
        | "p001-view-rain-physics"
        | "p001-view-rain-physics-scratch"
        | "p001-view-rocketbox"
        | "p001-view-rocketbox-scratch"
        | "p001-view"
        | "p001-view-live"
        | "p001-anim"
        | "p001-anim-r2"
        | "p001-vita"
        | "p001"
        | "p001-mouse"
        | "p001-hz240"
        => {
            eprintln!(
                "view-rocketbox-physics: refusing to write accepted/foreign dest {}; using scratch",
                out.display()
            );
            *out = PathBuf::from("/workspace/character-platform-preview-p001-view-rocketbox-physics-scratch");
        }
        _ => {}
    }
}

fn print_help() {
    eprintln!(
        "character-desktop — Prototype 001 runner\n\n\
         Usage:\n\
         \n  character-desktop p001 [--out DIR] [--asset PATH] [--hz 120] [--no-render]\n\
         \n  character-desktop mouse [--out DIR] [--asset PATH] [--hz 120] [--no-render]\n\
         \n  character-desktop interactive [--out DIR] [--asset PATH] [--hz 120]\n\n\
         p001     Import, animation, physics hold, collapse, scripted wrist grab, record/replay.\n\
         mouse    Same spring-joint grab driven by injected pointer events (the mouse code path).\n\
         anim     Track authored arm_wave (default out p001-anim-r2).\n\
         vita     Vita.vrm through the Prototype 001 pipeline (default out p001-vita).\n\
         soft     MPFB2 left-thigh Rapier lattice (default out p002-soft-scratch; do not overwrite accepted soft folders).\n\
         cloth    Vita.vrm skirt Rapier cloth prototype (default out p002-cloth-vita-scratch; do not overwrite accepted cloth folders).\n\
         hair     Vita.vrm hair Rapier spring bones (default out p002-hair-vita-scratch; do not overwrite accepted hair folders).\n\
         bust     Vita.vrm bust Rapier soft tissue (default out p002-bust-vita-scratch; do not overwrite accepted folders).\n\
         l3       Vita.vrm skirt+hair+bust together (default out p002-vita-l3-scratch; do not overwrite accepted folders).\n\
         l3-r2    Vita L3 quiet-press isolation (default out p002-vita-l3-r2-scratch; do not overwrite p002-vita-l3).\n\
         view     character-asset viewer/adjuster stills (default out p001-view-scratch; do not overwrite p001-view).\n\
         view-live  live orbit/pan window of a core pose (`view --live`). --capture writes stills (default out p001-view-live-scratch; do not overwrite p001-view).\n\
         view-adjust  live bone picker/adjust (`view-live --edit`). --capture writes stills (default out p001-view-adjust-scratch; do not overwrite accepted folders).\n\
         view-play  live kinematic clip playback (`view-live --play`). --capture writes stills (default out p001-view-play-scratch; do not overwrite accepted folders).\n\
         view-switch  live Vita/MPFB2 character switch (`view-live --switch`). --capture writes stills (default out p001-view-switch-scratch; do not overwrite accepted folders).\n\
         view-project  live project save/restore (`view-live --project-mode`). --project FILE, --capture writes stills (default out p001-view-project-scratch; do not overwrite accepted folders).\n\
         view-project-r2  project schema 2 also restores visibility + morph (`view-live --project-r2`). --capture writes stills (default out p001-view-project-r2-scratch; do not overwrite accepted folders).\n\
         view-stage  Vita and MPFB2 together in one window (`view-live --stage`). --capture writes stills (default out p001-stage-scratch; do not overwrite accepted folders).\n\
         view-stage-pick  click-to-select a figure on the stage (`view-live --stage-pick`). Ctrl+LMB ray/hit; --capture writes stills (default out p001-stage-pick-scratch; do not overwrite accepted folders).\n\
         view-stage-project  save/load the stage in the same window (`view-live --stage-project`). S/L; --capture writes stills (default out p001-stage-project-scratch; do not overwrite accepted folders, including p001-stage-project, or single-character project.json files).\n\
         view-stage-project-r2  stage project schema 2 also restores per-figure visibility + morph (`view-live --stage-project-r2`). H/A/B/K and S/L; --capture writes stills (default out p001-stage-project-r2-scratch; do not overwrite accepted folders, including p001-stage-project).\n\
         view-stage-record  kinematic stage recording: one figure plays, the other stays put (`view-live --stage-record`). R/T record/stop, P play back stored poses, E export frames; --capture writes stills (default out p001-stage-record-scratch; do not overwrite accepted folders, including p001-record and p001-stage-project).\n\
         view-record  kinematic clip recording and PNG export (`view-live --record`). R/T record/stop, P play back stored poses, E export frames, V encode if ffmpeg is installed; --capture writes stills (default out p001-record-scratch; do not overwrite accepted folders, including p001-record).\n\
         view-record-r2  denser 60 fps PNG export of the same arm_wave raise, plus a short ffmpeg mp4 when an encoder is already installed (`view-live --record-r2`). --capture writes stills (default out p001-record-r2-scratch; do not overwrite p001-record or other accepted folders).\n\
         view-visibility  live hide/show named parts (`view-live --visibility`). --part NAME, --capture writes stills (default out p001-view-visibility-scratch; do not overwrite accepted folders).\n\
         view-lights  adjustable scene lighting in the live viewer (`view-live --lights`). [ ] cycle setups, 1/2 presets, -/= intensity; --capture writes stills (default out p001-view-lights-scratch; do not overwrite accepted folders).\n\
         view-body  live body-shape sliders on the derived MPFB2 asset (`view-live --body`). [ ] cycle Weight/Cupsize/TorsoWidth/Hips/Stomach, -/= weight, 1 full, 0/R reset; --capture writes stills (default out p001-view-body-scratch; do not overwrite accepted folders).\n\
         view-textures  fix MPFB2 blotchy skin / red eyes in the preview path (`view-textures`). T toggles the material correction; --capture writes baseline, fixed, compare, and Vita stills (default out p001-view-textures-scratch; official stills only under p001-view-textures).\n\
         view-bust  official MPFB2 Cupsize (large-bust) control plus kinematic arm_wave (`view-live --large-bust`). B set Cupsize=1.0, Space play, M mid, P peak; --capture writes stills (default out p001-view-bust-scratch; official stills only under p001-view-bust).\n\
         view-import  one-way Blender conversion of retained .fbx / .blend sources to a standardized GLB (`view-live --import`). Live window loads the converted asset; --capture injects the same convert + load APIs (default out p001-view-import-scratch; official stills only under p001-view-import).\n\
         view-browser  project asset browser: list, select, load, and unload catalog characters (`view-live --browser`). On-screen list of samples, generated GLBs, and sources; --capture injects the same catalog APIs (default out p001-view-browser-scratch; official stills only under p001-view-browser).\n\
         view-shape-proxies  Stage 3 first cut: official body-shape changes rebuild rigid collision proxies (`view-live --shape-proxies`). [ ] cycle, -/= weight, 1 full, 0/R reset, P toggle proxy draw, F front; --capture injects the same BodyShape + proxy-rebuild APIs (default out p003-shape-proxies-scratch; official stills only under p003-shape-proxies).\n\
         view-shape-soft  Stage 3 first cut: official body-shape changes rebuild the left-thigh Rapier soft lattice (`view-live --shape-soft`). [ ] cycle, -/= weight, 1 full, 0/R reset, Space press, F front, C thigh; --capture injects the same BodyShape + lattice-refit APIs (default out p003-shape-soft-scratch; official stills only under p003-shape-soft).\n\
         view-props  Stage 4 first cut: a rigid studio crate and character-to-prop contact (`view-live --props`). Space shoves the left hand into the crate (grab constraint, not a teleport), 0/R reset, F front; --capture injects the same spawn_prop + set_grab APIs (default out p004-props-scratch; official stills only under p004-props).\n\
         view-writeback  Stage 5 first cut: one-way Blender animation writeback (`view-live --writeback`). Plays the embedded arm_wave from data/generated/MPFB2-Adult-arm-wave.glb (the written-back file, not the authored clip on the accepted sample). Space play/pause, 0 rest, 1 mid, 2 peak; --capture injects the same ClipPlayer APIs (default out p005-writeback-scratch; official stills only under p005-writeback).\n\
         view-timeline  Stage 5 first cut: a visible timeline playhead for the accepted arm_wave clip (`view-live --timeline`). Space play/pause, 0 rest, M mid, P peak, arrows or [ ] step, click the bar to scrub; --capture injects the same Timeline::seek_mark / scrub APIs (default out p005-timeline-scratch; official stills only under p005-timeline).\n\
         view-blend  Stage 5 first cut: pose blending of two existing poses (`view-live --blend`). Default A=arm_wave rest, B=arm_wave peak. -/= weight, 0/1 endpoints, 5/M mid 0.5, [ ] also rest vs left_arm_push; --capture injects the same PoseBlend::set_weight APIs (default out p005-blend-scratch; official stills only under p005-blend).\n\
         view-events  Stage 5 first cut: named interaction events on the accepted arm_wave timeline (`view-live --events`). Markers at mid 0.45s and peak 0.90s. Space play/pause, 0/R reset, M mid, P peak; crossing a marker fires a visible lighting + cue change. --capture injects the same EventedTimeline::seek_mark / reset APIs (default out p005-events-scratch; official stills only under p005-events).\n\
         view-face-refit  Refit MPFB2 eyes, teeth, and brows when an official head/face shape is applied (`view-live --face-refit`). Loads the derived face-shapes GLB (not the body-shapes asset used by view-body). [ ] cycle HeadTransUp and other official head targets, T toggles the refit for an honest before/after; F face close-up. --capture injects the same BodyShape + FaceAccessoryRefit APIs (default out p001-view-face-refit-r2-scratch; official stills only under p001-view-face-refit-r2; do not overwrite p001-view-face-refit).\n\
         view-rain        Third character sample: official Blender Studio Rain (CC-BY) derived GLB. Rest stills, optional official-bone arm pose. Default out p001-view-rain-scratch; official stills only under p001-view-rain.\n\
         view-rain-physics  Rain first-cut physics / interaction on the existing Prototype 001 anim-track path (rigid proxy, PD, stance, spring-joint grab). Default out p001-view-rain-physics-scratch; official stills only under p001-view-rain-physics. Does not overwrite p001-view-rain or p001-anim-r2.\n\
         view-rocketbox   Fourth character sample: official Microsoft Rocketbox Male_Adult_04 (MIT) derived GLB. Rest stills, optional official-bone arm pose. Default out p001-view-rocketbox-scratch; official stills only under p001-view-rocketbox.\n\
         view-rocketbox-physics  Rocketbox Male_Adult_04 first-cut physics / interaction on the existing Prototype 001 anim-track path (rigid proxy, PD, stance, spring-joint grab). Default out p001-view-rocketbox-physics-scratch; official stills only under p001-view-rocketbox-physics. Does not overwrite p001-view-rocketbox, p001-view-rain-physics, or p001-anim-r2.\n\

         view-morph  live named morph/expression weights (`view-live --morph-mode`). --morph NAME, --capture writes stills (default out p001-view-morph-scratch; do not overwrite accepted folders).\n\
         view-pick  live click-to-pick a bone (`view-live --pick`). Ctrl+LMB ray/hit; --capture writes stills (default out p001-view-pick-scratch; do not overwrite accepted folders).\n\
         interactive  Bevy window: click a wrist, drag, release. Esc/Q quits.\n\
         Physics stills are rendered with Bevy unless --no-render is set.\n"
    );
}
