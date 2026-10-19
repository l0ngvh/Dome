use crate::tests::fixtures::{TestDome, monitor, window};
use crate::{MonitorHandle, PixelRect, ReportedMonitor};
use insta::assert_snapshot;

#[test]
fn boot_with_reserved_area_shrinks_work_area_by_its_insets() {
    let mut dome = TestDome::new(
        "return { reserved_area = function() return { top = 2, bottom = 1, left = 3, right = 4 } end }",
    );
    dome.open_focused(window("w0"));
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 3,2 93x17 border 1
      w0 4,3 91x15 highlighted spawn=right
                                                                                                 
     ******************************************************************************************* 
     *                                                                                         * 
     *                                                                                         * 
     *                                                                                         * 
     *                                                                                         * 
     *                                                                                         * 
     *                                                                                         * 
     *                                            w0                                           * 
     *                                                                                         * 
     *                                                                                         * 
     *                                                                                         * 
     *                                                                                         * 
     *                                                                                         * 
     *                                                                                         * 
     *******************************************************************************************
    ");

    let mut collapsed =
        TestDome::new("return { reserved_area = function() return { top = 30, left = 120 } end }");
    assert_snapshot!(collapsed.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 100,20 0x0 border 1
    ");

    {
        use crate::tests::fixtures::monitor_in;
        use crate::{Physical, PixelRect};

        let work_area = PixelRect::<Physical>::new(0, 0, 100, 20);
        let mut scaled = TestDome::<Physical>::boot(
            "return { reserved_area = function(monitor)
                if monitor.name == 'DELL' then return { top = 1, bottom = 1 } end
            end }",
            None,
            work_area,
        );
        scaled.add_monitor(monitor_in("DELL", [100, 0, 100, 20]).scale(1.5));
        let mut reference = TestDome::<Physical>::boot("return {}", None, work_area);
        reference.add_monitor(monitor_in("DELL", [100, 2, 100, 16]).scale(1.5));
        assert_eq!(scaled.snapshot(), reference.snapshot());
    }
}

#[test]
fn add_monitor_applies_reserved_area_for_each_monitor_name() {
    let mut dome = TestDome::new(
        "return { reserved_area = function(monitor)
            if monitor.name == 'DELL' then return { top = 3, left = 1, right = 5 } end
            return { top = 1, left = 1 }
        end }",
    );
    dome.open_focused(window("w0"));
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 1,1 99x19 border 1
      w0 2,2 97x17 highlighted spawn=right
                                                                                                       
     ************************************************************************************************* 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *                                               w0                                              * 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *************************************************************************************************
    ");
    dome.add_monitor(monitor("DELL", [100, 0, 100, 20]));
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused), 0 on DELL (visible)
    primary 1,1 99x19 border 1
      w0 2,2 97x17 highlighted spawn=right
    DELL 101,3 94x17 border 1
                                                                                                       
     ************************************************************************************************* 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *                                               w0                                              * 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *                                                                                               * 
     *************************************************************************************************
    ");
}

#[test]
fn boot_with_unusable_reserved_area_reserves_only_usable_insets() {
    let mut reference = TestDome::new("return {}");
    reference.open_focused(window("w0"));
    let expected = reference.snapshot();
    assert_snapshot!(expected, @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x18 highlighted spawn=right
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w0                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");
    for reserved_area in [
        "function() error('boom') end",
        "function() return 5 end",
        "function() return 'top' end",
        "function() return true end",
        "function() return nil end",
        "5",
    ] {
        let mut dome = TestDome::new(&format!("return {{ reserved_area = {reserved_area} }}"));
        dome.open_focused(window("w0"));
        assert_eq!(dome.snapshot(), expected, "{reserved_area}");
    }
    let mut dome = TestDome::new(
        "return { reserved_area = function() return { top = -1, bottom = 1.5, left = '3', right = 4 } end }",
    );
    dome.open_focused(window("w0"));
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 96x20 border 1
      w0 1,1 94x18 highlighted spawn=right
                                                                                                    
     ********************************************************************************************** 
     *                                                                                            * 
     *                                                                                            * 
     *                                                                                            * 
     *                                                                                            * 
     *                                                                                            * 
     *                                                                                            * 
     *                                                                                            * 
     *                                             w0                                             * 
     *                                                                                            * 
     *                                                                                            * 
     *                                                                                            * 
     *                                                                                            * 
     *                                                                                            * 
     *                                                                                            * 
     *                                                                                            * 
     *                                                                                            * 
     **********************************************************************************************
    ");
}

#[test]
fn reload_with_new_reserved_area_applies_its_insets() {
    let mut dome = TestDome::new("return { reserved_area = function() return { top = 2 } end }");
    dome.open_focused(window("w0"));
    assert!(dome.reload("return { reserved_area = function() return { top = 4, left = 3 } end }"));
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 3,4 97x16 border 1
      w0 4,5 95x14 highlighted spawn=right
                                                                                                     
     *********************************************************************************************** 
     *                                                                                             * 
     *                                                                                             * 
     *                                                                                             * 
     *                                                                                             * 
     *                                                                                             * 
     *                                              w0                                             * 
     *                                                                                             * 
     *                                                                                             * 
     *                                                                                             * 
     *                                                                                             * 
     *                                                                                             * 
     *                                                                                             * 
     ***********************************************************************************************
    ");
    assert!(dome.reload("return {}"));
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x18 highlighted spawn=right
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w0                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");
}

#[test]
fn initial_reserved_areas_apply_final_unique_names_with_margins_three_seven_eleven() {
    let reported = |name: &str, handle: isize, x| ReportedMonitor {
        handle: MonitorHandle::new(handle),
        device_name: name.to_owned(),
        bounds: PixelRect::<crate::Logical>::new(x, 0, 100, 20).to_dimension(),
        work_area: PixelRect::<crate::Logical>::new(x, 0, 100, 20),
        scale: Some(1.0),
        cg_display_id: None,
        gdi_device: None,
    };
    let mut dome = TestDome::try_boot_with_topology(
        "return { reserved_area = function(monitor)
            local tops = { ['same #1'] = 3, ['same #2'] = 7, other = 11 }
            return { top = tops[monitor.name] }
        end }",
        None,
        vec![
            reported("same", 100, 100),
            reported("other", 200, 200),
            reported("same", 0, 0),
        ],
        MonitorHandle::new(200),
    )
    .unwrap();

    let state = dome.published_state();
    for (name, expected_work_area) in [
        ("same #1", PixelRect::new(0, 3, 100, 17)),
        ("same #2", PixelRect::new(100, 7, 100, 13)),
        ("other", PixelRect::new(200, 11, 100, 9)),
    ] {
        let monitor = state
            .monitors
            .iter()
            .find(|monitor| monitor.unique_name == name)
            .unwrap();
        assert_eq!(monitor.work_area, expected_work_area, "{name} work area");
    }
}
