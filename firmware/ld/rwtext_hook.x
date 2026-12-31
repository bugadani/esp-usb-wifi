/* Runs the USB driver from RAM. The USB controller has only small buffers, and code that waits for
   the flash cache refills them too late. This makes downloads about 1.5 times as fast. */
*(.literal.*synopsys_otg* .text.*synopsys_otg*)
/* The interrupt handler of the driver is inlined into this function of esp-hal. */
*(.literal.*otg_fs_device_interrupt* .text.*otg_fs_device_interrupt*)
