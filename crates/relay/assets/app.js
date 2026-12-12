"use strict";

// Icons from Zeron (MIT): [viewBox, svg attributes, body].
const ICONS = {
  "back": ["0 0 24 24", "fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.75\" stroke-linecap=\"round\" stroke-linejoin=\"round\"", "<path d=\"M14.75 17.5 9.25 12 14.75 6.5\"/>"],
  "refresh": ["0 0 24 24", "fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.75\" stroke-linecap=\"round\" stroke-linejoin=\"round\"", "<path d=\"M20 12a8 8 0 1 1-2.34-5.66L19.8 8.5M19.8 4.25V8.5h-4.25\"/>"],
  "chevDown": ["0 0 24 24", "fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.75\" stroke-linecap=\"round\" stroke-linejoin=\"round\"", "<path d=\"M17.5 9.25 12 14.75 6.5 9.25\"/>"],
  "chevRight": ["0 0 24 24", "fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.75\" stroke-linecap=\"round\" stroke-linejoin=\"round\"", "<path d=\"M9.25 6.5 14.75 12 9.25 17.5\"/>"],
  "image": ["0 0 24 24", "fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.75\" stroke-linecap=\"round\" stroke-linejoin=\"round\"", "<rect x=\"4.75\" y=\"4.75\" width=\"14.5\" height=\"14.5\" rx=\"3\"/><circle cx=\"9.5\" cy=\"9.5\" r=\"1.5\"/><path d=\"m19.25 15.5-4-4-8.5 7.75\"/>"],
  "plus": ["0 0 24 24", "fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.75\" stroke-linecap=\"round\" stroke-linejoin=\"round\"", "<path d=\"M12 5v14M5 12h14\"/>"],
  "diff": ["0 0 24 24", "fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\"", "<path d=\"M14.5 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V7.5z\"/><path d=\"M14 3v5h5M12 10.5v5M9.5 13h5M9.5 18h5\"/>"],
  "more": ["0 0 24 24", "fill=\"none\"", "<g fill=\"currentColor\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><circle cx=\"3.75\" cy=\"12\" r=\"1\"/><circle cx=\"12\" cy=\"12\" r=\"1\"/><circle cx=\"20.25\" cy=\"12\" r=\"1\"/></g>"],
  "send": ["0 0 24 24", "", "<path fill=\"none\" stroke=\"currentColor\" stroke-linecap=\"round\" stroke-linejoin=\"round\" stroke-width=\"1.5\" d=\"M12 20V4m0 0l6 6m-6-6l-6 6\"/>"],
  "stop": ["0 0 10 10", "", "<rect x=\"1\" y=\"1\" width=\"8\" height=\"8\" rx=\"2\" fill=\"currentColor\"/>"],
  "mic": ["0 0 24 24", "fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.75\" stroke-linecap=\"round\"", "<rect x=\"8.75\" y=\"2.75\" width=\"6.5\" height=\"11.5\" rx=\"3.25\"/><path d=\"M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5v3.75\"/>"],
  "search": ["0 0 24 24", "", "<g fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\"><circle cx=\"11.5\" cy=\"11.5\" r=\"9.5\"/><path stroke-linecap=\"round\" d=\"M18.5 18.5L22 22\"/></g>"],
  "bell": ["0 0 24 24", "", "<g fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\"><path d=\"M18.75 9.71v-.705C18.75 5.136 15.726 2 12 2S5.25 5.136 5.25 9.005v.705a4.4 4.4 0 0 1-.692 2.375L3.45 13.81c-1.011 1.574-.239 3.716 1.52 4.214a25.8 25.8 0 0 0 14.06 0c1.759-.498 2.531-2.64 1.52-4.214l-1.108-1.725a4.4 4.4 0 0 1-.692-2.375Z\"/><path stroke-linecap=\"round\" d=\"M7.5 19c.655 1.748 2.422 3 4.5 3s3.845-1.252 4.5-3\"/></g>"],
  "copy": ["0 0 24 24", "", "<g fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\"><path d=\"M6.6 11.4c0-2.263 0-3.394.703-4.097C8.006 6.6 9.137 6.6 11.4 6.6h4.8c2.263 0 3.394 0 4.097.703c.703.703.703 1.834.703 4.097v4.8c0 2.263 0 3.394-.703 4.097c-.703.703-1.834.703-4.097.703h-4.8c-2.263 0-3.394 0-4.097-.703C6.6 19.594 6.6 18.463 6.6 16.2z\"/><path d=\"M17.396 6.6c-.005-1.774-.05-2.707-.657-3.314C16.036 2.583 14.905 2.583 12.642 2.583h-3.6c-2.263 0-3.394 0-4.097.703c-.703.703-.703 1.834-.703 4.097v3.6c0 2.263 0 3.394.703 4.097c.433.433.996.587 1.655.635\"/></g>"],
  "check": ["0 0 16 16", "fill=\"none\"", "<path d=\"M3.5 8.5l3 3 6-7\" stroke=\"currentColor\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"],
  "terminal": ["0 0 16 16", "fill=\"none\"", "<rect x=\"1.75\" y=\"2.25\" width=\"12.5\" height=\"11.5\" rx=\"3.25\" stroke=\"currentColor\" stroke-width=\"1.25\"/><path d=\"M4.75 6.1 6.65 8l-1.9 1.9\" stroke=\"currentColor\" stroke-width=\"1.25\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M8.4 10.4h2.85\" stroke=\"currentColor\" stroke-width=\"1.25\" stroke-linecap=\"round\"/>"],
  "read": ["0 0 24 24", "", "<g fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\"><path d=\"M3 10c0-3.771 0-5.657 1.172-6.828S7.229 2 11 2h2c3.771 0 5.657 0 6.828 1.172S21 6.229 21 10v4c0 3.771 0 5.657-1.172 6.828S16.771 22 13 22h-2c-3.771 0-5.657 0-6.828-1.172S3 17.771 3 14z\"/><path stroke-linecap=\"round\" d=\"M8 10h8m-8 4h5\"/></g>"],
  "edit": ["0 0 24 24", "", "<path fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" d=\"m14.36 4.079l.927-.927a3.932 3.932 0 0 1 5.561 5.561l-.927.927m-5.56-5.561s.115 1.97 1.853 3.707C17.952 9.524 19.92 9.64 19.92 9.64m-5.56-5.561l-8.522 8.52c-.577.578-.866.867-1.114 1.185a6.6 6.6 0 0 0-.749 1.211c-.173.364-.302.752-.56 1.526l-1.094 3.281m17.6-10.162L11.4 18.16c-.577.577-.866.866-1.184 1.114a6.6 6.6 0 0 1-1.211.749c-.364.173-.751.302-1.526.56l-3.281 1.094m0 0l-.802.268a1.06 1.06 0 0 1-1.342-1.342l.268-.802m1.876 1.876l-1.876-1.876\"/>"],
  "fetch": ["0 0 24 24", "", "<g fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\"><path d=\"M22 12a10 10 0 1 1-20.001 0A10 10 0 0 1 22 12Z\"/><path d=\"M16 12c0 1.313-.104 2.614-.305 3.827c-.2 1.213-.495 2.315-.867 3.244c-.371.929-.812 1.665-1.297 2.168c-.486.502-1.006.761-1.531.761s-1.045-.259-1.53-.761c-.486-.503-.927-1.24-1.298-2.168c-.372-.929-.667-2.03-.868-3.244A23.6 23.6 0 0 1 8 12c0-1.313.103-2.614.304-3.827s.496-2.315.868-3.244c.371-.929.812-1.665 1.297-2.168C10.955 2.26 11.475 2 12 2s1.045.259 1.53.761c.486.503.927 1.24 1.298 2.168c.372.929.667 2.03.867 3.244C15.897 9.386 16 10.687 16 12Z\"/><path stroke-linecap=\"round\" d=\"M2 12h20\"/></g>"],
  "github": ["0 0 16 16", "", "<path fill=\"currentColor\" d=\"M8 0a8 8 0 0 0-2.53 15.59c.4.07.55-.17.55-.38v-1.49c-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82a7.42 7.42 0 0 1 4 0c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48v2.2c0 .21.15.46.55.38A8.01 8.01 0 0 0 8 0Z\"/>"],
  "bitbucket": ["0 0 24 24", "", "<path fill=\"currentColor\" fill-rule=\"evenodd\" clip-rule=\"evenodd\" d=\"M2.65 3C2.29 3 2 3.3 2 3.66c0 .04 0 .08.01.12l2.73 16.58c.07.42.43.73.86.74h13.09c.32 0 .6-.23.65-.55L22 3.78a.66.66 0 0 0-.54-.77.6.6 0 0 0-.11-.01H2.65zm11.46 11.98H9.94l-1.13-5.9h6.41l-1.11 5.9z\"/>"],
  "pr-open": ["0 0 16 16", "", "<path fill=\"currentColor\" d=\"M1.5 3.25a2.25 2.25 0 1 1 3 2.122v5.256a2.251 2.251 0 1 1-1.5 0V5.372A2.25 2.25 0 0 1 1.5 3.25Zm5.677-.177L9.573.677A.25.25 0 0 1 10 .854V2.5h1A2.5 2.5 0 0 1 13.5 5v5.628a2.251 2.251 0 1 1-1.5 0V5a1 1 0 0 0-1-1h-1v1.646a.25.25 0 0 1-.427.177L7.177 3.427a.25.25 0 0 1 0-.354ZM3.75 2.5a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm0 9.5a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm8.25.75a.75.75 0 1 0 1.5 0 .75.75 0 0 0-1.5 0Z\"/>"],
  "pr-draft": ["0 0 16 16", "", "<path fill=\"currentColor\" d=\"M3.25 1A2.25 2.25 0 0 1 4 5.372v5.256a2.251 2.251 0 1 1-1.5 0V5.372A2.251 2.251 0 0 1 3.25 1Zm9.5 14a2.25 2.25 0 1 1 0-4.5 2.25 2.25 0 0 1 0 4.5ZM2.5 3.25a.75.75 0 1 0 1.5 0 .75.75 0 0 0-1.5 0ZM3.25 12a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm9.5 0a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5ZM14 7.5a1.25 1.25 0 1 1-2.5 0 1.25 1.25 0 0 1 2.5 0Zm0-4.25a1.25 1.25 0 1 1-2.5 0 1.25 1.25 0 0 1 2.5 0Z\"/>"],
  "pr-merged": ["0 0 16 16", "", "<path fill=\"currentColor\" d=\"M5.45 5.154A4.25 4.25 0 0 0 9.25 7.5h1.378a2.251 2.251 0 1 1 0 1.5H9.25A5.734 5.734 0 0 1 5 7.123v3.505a2.25 2.25 0 1 1-1.5 0V5.372a2.25 2.25 0 1 1 1.95-.218ZM4.25 13.5a.75.75 0 1 0 0-1.5.75.75 0 0 0 0 1.5Zm8.5-4.5a.75.75 0 1 0 0-1.5.75.75 0 0 0 0 1.5ZM5 3.25a.75.75 0 1 0 0 .005V3.25Z\"/>"],
  "pr-closed": ["0 0 16 16", "", "<path fill=\"currentColor\" d=\"M3.25 1A2.25 2.25 0 0 1 4 5.372v5.256a2.251 2.251 0 1 1-1.5 0V5.372A2.251 2.251 0 0 1 3.25 1Zm9.5 5.5a.75.75 0 0 1 .75.75v3.378a2.251 2.251 0 1 1-1.5 0V7.25a.75.75 0 0 1 .75-.75Zm-2.03-5.273a.75.75 0 0 1 1.06 0l.97.97.97-.97a.748.748 0 0 1 1.265.332.75.75 0 0 1-.205.729l-.97.97.97.97a.751.751 0 0 1-.018 1.042.751.751 0 0 1-1.042.018l-.97-.97-.97.97a.749.749 0 0 1-1.275-.326.749.749 0 0 1 .215-.734l.97-.97-.97-.97a.75.75 0 0 1 0-1.06ZM2.5 3.25a.75.75 0 1 0 1.5 0 .75.75 0 0 0-1.5 0ZM3.25 12a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm9.5 0a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Z\"/>"],
  "todo": ["0 0 24 24", "", "<g fill=\"none\" stroke=\"currentColor\" stroke-linecap=\"round\" stroke-width=\"1.5\"><path stroke-linejoin=\"round\" d=\"M2 5.5L3.214 7L7.5 3M2 12.5L3.214 14L7.5 10M2 19.5L3.214 21L7.5 17\"/><path d=\"M22 19H12m10-7H12m10-7H12\"/></g>"],
  "tool": ["0 0 24 24", "", "<path fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" d=\"M2.5 6.5c0-1.886 0-2.828.586-3.414S4.614 2.5 6.5 2.5s2.828 0 3.414.586s.586 1.528.586 3.414s0 2.828-.586 3.414s-1.528.586-3.414.586s-2.828 0-3.414-.586S2.5 8.386 2.5 6.5Zm11 11c0-1.886 0-2.828.586-3.414s1.528-.586 3.414-.586s2.828 0 3.414.586s.586 1.528.586 3.414s0 2.828-.586 3.414s-1.528.586-3.414.586s-2.828 0-3.414-.586s-.586-1.528-.586-3.414Zm-11 0c0-1.886 0-2.828.586-3.414S4.614 13.5 6.5 13.5s2.828 0 3.414.586s.586 1.528.586 3.414s0 2.828-.586 3.414s-1.528.586-3.414.586s-2.828 0-3.414-.586S2.5 19.386 2.5 17.5Zm11-11c0-1.886 0-2.828.586-3.414S15.614 2.5 17.5 2.5s2.828 0 3.414.586s.586 1.528.586 3.414s0 2.828-.586 3.414s-1.528.586-3.414.586s-2.828 0-3.414-.586S13.5 8.386 13.5 6.5Z\"/>"],
  "laptop": ["0 0 24 24", "", "<g fill=\"none\"><path stroke=\"currentColor\" stroke-linecap=\"round\" stroke-width=\"1.5\" d=\"M19.647 15.536H4.353m15.294 0V8c0-1.886 0-2.828-.586-3.414C18.476 4 17.533 4 15.647 4H8.353c-1.886 0-2.828 0-3.414.586S4.353 6.114 4.353 8v7.536m15.294 0l1.744 1.8l.088.092a2 2 0 0 1 .52 1.284l.001.127c0 .15 0 .224-.004.287a2 2 0 0 1-1.87 1.87a5 5 0 0 1-.287.004H4.161c-.15 0-.224 0-.287-.004a2 2 0 0 1-1.87-1.87C2 19.063 2 18.988 2 18.84l.001-.127a2 2 0 0 1 .52-1.284l.088-.092l1.744-1.8M9.5 18.5h5\"/><path fill=\"currentColor\" d=\"M12.75 6.75a.75.75 0 1 1-1.5 0a.75.75 0 0 1 1.5 0\"/></g>"],
  "logout": ["0 0 24 24", "", "<g fill=\"none\" stroke=\"currentColor\" stroke-linecap=\"round\" stroke-width=\"1.5\"><path d=\"M9.002 7c.012-2.175.109-3.353.877-4.121C10.758 2 12.172 2 15 2h1c2.829 0 4.243 0 5.122.879C22 3.757 22 5.172 22 8v8c0 2.828 0 4.243-.878 5.121C20.242 22 18.829 22 16 22h-1c-2.828 0-4.242 0-5.121-.879c-.768-.768-.865-1.946-.877-4.121\"/><path stroke-linejoin=\"round\" d=\"M15 12H2m0 0l3.5-3M2 12l3.5 3\"/></g>"],
  "trash": ["0 0 24 24", "", "<path fill=\"none\" stroke=\"currentColor\" stroke-linecap=\"round\" stroke-width=\"1.5\" d=\"M9.17 4a3.001 3.001 0 0 1 5.66 0m5.67 2h-17m15.333 2.5l-.46 6.9c-.177 2.654-.265 3.981-1.13 4.79s-2.196.81-4.856.81h-.774c-2.66 0-3.991 0-4.856-.81c-.865-.809-.954-2.136-1.13-4.79l-.46-6.9M9.5 11l.5 5m4.5-5l-.5 5\"/>"],
  "skill": ["0 0 24 24", "fill=\"none\" stroke=\"currentColor\" stroke-linecap=\"round\"", "<path stroke-width=\"1.5\" d=\"M3.84453 7.92226C2.71849 6.79623 2.71849 4.97056 3.84453 3.84453C4.97056 2.71849 6.79623 2.71849 7.92226 3.84453L20.1555 16.0777C21.2815 17.2038 21.2815 19.0294 20.1555 20.1555C19.0294 21.2815 17.2038 21.2815 16.0777 20.1555L3.84453 7.92226Z\"/><path stroke-width=\"1.5\" d=\"M6 10L10 6\"/><path d=\"M16.1 2.30719C16.261 1.8976 16.8385 1.8976 16.9994 2.30719L17.4298 3.40247C17.479 3.52752 17.5776 3.62651 17.7022 3.67583L18.7934 4.1078C19.2015 4.26934 19.2015 4.849 18.7934 5.01054L17.7022 5.44252C17.5776 5.49184 17.479 5.59082 17.4298 5.71587L16.9995 6.81115C16.8385 7.22074 16.261 7.22074 16.1 6.81116L15.6697 5.71587C15.6205 5.59082 15.5219 5.49184 15.3973 5.44252L14.3061 5.01054C13.898 4.849 13.898 4.26934 14.3061 4.1078L15.3973 3.67583C15.5219 3.62651 15.6205 3.52752 15.6697 3.40247L16.1 2.30719Z\"/><path d=\"M19.9672 9.12945C20.1281 8.71987 20.7057 8.71987 20.8666 9.12945L21.0235 9.5288C21.0727 9.65385 21.1713 9.75284 21.2959 9.80215L21.6937 9.95965C22.1018 10.1212 22.1018 10.7009 21.6937 10.8624L21.2959 11.0199C21.1713 11.0692 21.0727 11.1682 21.0235 11.2932L20.8666 11.6926C20.7057 12.1022 20.1281 12.1022 19.9672 11.6926L19.8103 11.2932C19.7611 11.1682 19.6625 11.0692 19.5379 11.0199L19.14 10.8624C18.732 10.7009 18.732 10.1212 19.14 9.95965L19.5379 9.80215C19.6625 9.75284 19.7611 9.65385 19.8103 9.5288L19.9672 9.12945Z\"/><path d=\"M5.1332 15.3072C5.29414 14.8976 5.87167 14.8976 6.03261 15.3072L6.18953 15.7065C6.23867 15.8316 6.33729 15.9306 6.46188 15.9799L6.85975 16.1374C7.26783 16.2989 7.26783 16.8786 6.85975 17.0401L6.46188 17.1976C6.33729 17.2469 6.23867 17.3459 6.18953 17.471L6.03261 17.8703C5.87167 18.2799 5.29414 18.2799 5.1332 17.8703L4.97628 17.471C4.92714 17.3459 4.82852 17.2469 4.70393 17.1976L4.30606 17.0401C3.89798 16.8786 3.89798 16.2989 4.30606 16.1374L4.70393 15.9799C4.82852 15.9306 4.92714 15.8316 4.97628 15.7065L5.1332 15.3072Z\"/>"],
  "close": ["0 0 16 16", "fill=\"none\"", "<path d=\"m4.75 4.75 6.5 6.5m0-6.5-6.5 6.5\" stroke=\"currentColor\" stroke-width=\"1.25\" stroke-linecap=\"round\"/>"],
  "alert": ["0 0 24 24", "", "<g fill=\"none\"><path stroke=\"currentColor\" stroke-width=\"1.5\" d=\"M5.312 10.762C8.23 5.587 9.689 3 12 3s3.77 2.587 6.688 7.762l.364.644c2.425 4.3 3.638 6.45 2.542 8.022S17.786 21 12.364 21h-.728c-5.422 0-8.134 0-9.23-1.572s.117-3.722 2.542-8.022z\"/><path stroke=\"currentColor\" stroke-linecap=\"round\" stroke-width=\"1.5\" d=\"M12 8v5\"/><circle cx=\"12\" cy=\"16\" r=\"1\" fill=\"currentColor\"/></g>"],
  "info": ["0 0 24 24", "", "<g fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\"><circle cx=\"12\" cy=\"12\" r=\"10\"/><path stroke-linecap=\"round\" d=\"M12 17v-6\"/><path stroke-linecap=\"round\" d=\"M12 7.5h.01\"/></g>"],
  "key": ["0 0 24 24", "", "<path fill=\"currentColor\" d=\"m18.977 5.023l.53-.53zm0 9.767l.53.53zM7.146 12.668l-.53-.53zM3.433 16.38l.53.53zm4.187 4.187l-.53-.53zm3.712-3.713l-.53-.53zm-8.323.736l-.745.083zm.232 2.089l-.745.083zm1.08 1.08l-.083.745zm2.089.232l.082-.745zm-2.886-.723l.53-.53zm.208.208l-.53.53zm3.672-8.845l-.726.187zm4.965 4.965l-.187.726zm-4.73.467a.75.75 0 1 0-1.055 1.066zm5.477-6.18a1.25 1.25 0 0 1 0-1.767l-1.06-1.06a2.75 2.75 0 0 0 0 3.889zm1.768 0a1.25 1.25 0 0 1-1.768 0l-1.06 1.062a2.75 2.75 0 0 0 3.889 0zm0-1.767a1.25 1.25 0 0 1 0 1.768l1.06 1.06a2.75 2.75 0 0 0 0-3.889zm1.06-1.06a2.75 2.75 0 0 0-3.889 0l1.061 1.06a1.25 1.25 0 0 1 1.768 0zm2.503-2.503a6.157 6.157 0 0 1 0 8.707l1.06 1.06a7.657 7.657 0 0 0 0-10.827zm1.06-1.06a7.657 7.657 0 0 0-10.828 0l1.06 1.06a6.157 6.157 0 0 1 8.708 0zM6.615 12.138L2.903 15.85l1.06 1.06l3.714-3.71zm1.535 8.959l1.24-1.24l-1.06-1.061l-1.24 1.24zm1.24-1.24l2.472-2.472l-1.06-1.061l-2.472 2.472zm-7.126-2.184l.232 2.089l1.49-.166l-.232-2.088zm1.974 3.831l2.089.232l.165-1.49l-2.088-.232zm-1.244-.706l.208.208l1.06-1.06l-.208-.209zm1.41-.784a.24.24 0 0 1-.141-.068l-1.061 1.06c.279.28.644.455 1.036.498zm-1.908-.252c.043.392.219.757.498 1.036l1.06-1.06a.24.24 0 0 1-.067-.142zm4.593.274a.73.73 0 0 1-.597.21l-.165 1.49a2.23 2.23 0 0 0 1.823-.64zM2.903 15.85a2.23 2.23 0 0 0-.64 1.823l1.491-.165a.73.73 0 0 1 .21-.597zm5.228-4.405A6.15 6.15 0 0 1 9.74 5.553l-1.06-1.06a7.65 7.65 0 0 0-2.002 7.325zm10.316 2.815a6.15 6.15 0 0 1-5.892 1.61l-.373 1.452a7.65 7.65 0 0 0 7.325-2.001zm-6.585 3.124c.056-.055.17-.1.32-.062l.373-1.453c-.588-.15-1.27-.028-1.753.455zM7.676 13.2c.483-.483.606-1.166.455-1.754l-1.453.373c.038.15-.007.264-.063.32zm1.711 5.594l-1.749-1.73l-1.054 1.066l1.749 1.73z\"/>"],
  "branch": ["0 0 24 24", "fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.75\" stroke-linecap=\"round\" stroke-linejoin=\"round\"", "<path d=\"M6 8.5v7M6 12h10a2 2 0 0 0 2-2V8.5\"/><circle cx=\"6\" cy=\"6.25\" r=\"2.25\"/><circle cx=\"6\" cy=\"17.75\" r=\"2.25\"/><circle cx=\"18\" cy=\"6.25\" r=\"2.25\"/>"],
  "home": ["0 0 24 24", "", "<g fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\"><path stroke-linecap=\"round\" d=\"M3 10.75L10.51 4.4c.86-.727 2.12-.727 2.98 0L21 10.75\"/><path d=\"M5 9.5V16c0 2.357 0 3.536.732 4.268C6.464 21 7.643 21 10 21h4c2.357 0 3.536 0 4.268-.732C19 19.536 19 18.357 19 16V9.5\"/><path stroke-linecap=\"round\" d=\"M12 21v-4\"/></g>"],
  "bot": ["0 0 24 24", "", "<rect x=\"4.75\" y=\"7.75\" width=\"14.5\" height=\"11.5\" rx=\"2.75\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\"/><path d=\"M12 7.5V5.25M9.25 12.25V14M14.75 12.25V14M2 12.5V15M22 12.5V15\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\"/><circle cx=\"12\" cy=\"3.75\" r=\"1.25\" fill=\"currentColor\"/>"],
};

const $ = (sel, root = document) => root.querySelector(sel);

function prIcon(url) {
  let host = "";
  try { host = new URL(url).hostname.toLowerCase(); } catch {}
  if (host === "github.com" || host.endsWith(".github.com") || host.includes("github")) return "github";
  if (host === "bitbucket.org" || host.endsWith(".bitbucket.org") || host.includes("bitbucket") || String(url).includes("/pull-requests/")) return "bitbucket";
  return "fetch";
}

function icon(name, cls = "") {
  const [box, attrs, body] = ICONS[name] || ICONS.tool;
  const wrap = document.createElement("span");
  wrap.innerHTML = `<svg class="i ${cls}" viewBox="${box}" ${attrs || 'fill="currentColor"'} aria-hidden="true">${body}</svg>`;
  return wrap.firstChild;
}

function modelMark(model) {
  const [provider, name = provider] = (model || "").split(/\/(.*)/);
  // A gateway like bifrost has no mark, so the model's family stands in.
  const family = [["claude", "anthropic"], ["gpt", "openai"], ["gemini", "google"], ["grok", "xai"]]
    .find(([prefix]) => name.startsWith(prefix))?.[1];
  const mark = PROVIDER_MARKS[provider] || PROVIDER_MARKS[family];
  if (!mark) return icon("bot");
  const wrap = document.createElement("span");
  wrap.innerHTML = `<svg class="i" viewBox="0 0 ${mark[0]} ${mark[0]}" fill="currentColor" aria-hidden="true">${mark[1]}</svg>`;
  return wrap.firstChild;
}

function glyph(kind, color) {
  const el = h("span", { class: `glyph ${kind}`, style: color ? { color } : null });
  if (kind === "spin") el.append(...Array.from({ length: 6 }, (_, i) => h("i", { style: { animationDelay: `${-[0, 1, 5, 2, 4, 3][i] / 6 * 0.75}s` } })));
  if (kind === "trail") el.append(...Array.from({ length: 9 }, (_, i) => {
    const row = Math.floor(i / 3), col = i % 3;
    return h("i", { style: { animationDelay: `${-(2 - row + Math.abs(col - 1)) / 4 * 0.75}s` } });
  }));
  if (kind === "check") el.append(icon("check"));
  return el;
}

function chatTitle(c) {
  return c.title || c.firstPrompt?.trim().split("\n")[0] || "Untitled chat";
}

function h(tag, attrs = {}, ...children) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs || {})) {
    if (value == null || value === false) continue;
    if (key.startsWith("on")) el.addEventListener(key.slice(2), value);
    else if (key === "html") el.innerHTML = value;
    // Custom properties (`--tone`) need setProperty; plain assignment drops them.
    else if (key === "style" && typeof value === "object") for (const [k, v] of Object.entries(value)) el.style.setProperty(k.replace(/[A-Z]/g, c => `-${c.toLowerCase()}`), v);
    else el.setAttribute(key, value === true ? "" : value);
  }
  for (const child of children.flat(Infinity)) {
    if (child == null || child === false) continue;
    el.append(child.nodeType ? child : String(child));
  }
  return el;
}

const esc = s => String(s).replace(/[&<>"']/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const haptic = (ms = 8) => navigator.vibrate?.(ms);

function ago(when) {
  const t = Date.parse(when);
  if (!t) return "";
  const s = Math.max(0, (Date.now() - t) / 1000);
  if (s < 60) return "now";
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  if (s < 86400) return `${Math.floor(s / 3600)}h`;
  if (s < 604800) return `${Math.floor(s / 86400)}d`;
  return `${Math.floor(s / 604800)}w`;
}

const statusOf = chat => (chat?.status || "idle").split(" ")[0];
const isStale = chat => /stale/.test(chat?.status || "");

const shortModel = m => (m || "").split("/").pop();
const modelProvider = m => {
  const i = (m || "").indexOf("/");
  return i > 0 ? m.slice(0, i) : "";
};
const modelLabel = m => m.label || shortModel(m.id) || m.id;
const reasoningName = level => ({ xhigh: "X-High" })[level] || (level ? level[0].toUpperCase() + level.slice(1) : "");

function scoreQuery(query, value) {
  if (!query) return 0;
  const needle = query.toLowerCase();
  let n = 0, score = 0, prev = false, boundary = true;
  for (const c of (value || "").toLowerCase()) {
    if (n < needle.length && c === needle[n]) {
      score += 10 + (prev ? 12 : 0) + (boundary ? 8 : 0);
      prev = true;
      n++;
    } else {
      prev = false;
    }
    boundary = !/[a-z0-9]/i.test(c);
  }
  return n === needle.length ? score : null;
}

const DEFAULT_LEVELS = ["off", "minimal", "low", "medium", "high"];

const catalogs = new Map();
function catalog(machine, refresh = false) {
  let entry = catalogs.get(machine);
  if (!entry) {
    entry = { ready: null, checked: 0, loading: false };
    catalogs.set(machine, entry);
  }
  if (!entry.loading && (refresh || Date.now() - entry.checked >= 10000)) {
    entry.loading = true;
    entry.promise = call(machine, "list_models").then(result => {
      entry.checked = Date.now();
      entry.default = result.default;
      entry.defaultReasoning = result.defaultReasoning;
      return (entry.ready = result.models || []);
    }, error => { entry.checked = Date.now(); throw error; })
      .finally(() => { entry.loading = false; });
  }
  return entry;
}

function ring(fraction, color) {
  const r = 6.25, c = 2 * Math.PI * r;
  const wrap = document.createElement("span");
  wrap.innerHTML = `<svg class="ring" viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="${r}" fill="none" stroke="currentColor" stroke-opacity=".2" stroke-width="1.6"/>`
    + (fraction > 0 ? `<circle cx="8" cy="8" r="${r}" fill="none" stroke="${color}" stroke-width="1.6" stroke-linecap="round" stroke-dasharray="${c * Math.min(fraction, 1)} ${c}" transform="rotate(-90 8 8)"/>` : "") + "</svg>";
  return wrap.firstChild;
}

/** Like "331.8k/272k". */
function contextReadout({ tokens, window: size }) {
  const k = value => (Math.round(value / 100) / 10) + "k";
  return (tokens == null ? "—" : k(tokens)) + "/" + k(size);
}

const TONES_DARK = ["#94a3b8", "#93c5fd", "#c4b5fd", "#fda4af", "#fcd34d", "#6ee7b7", "#5eead4", "#fdba74"];
const TONES_LIGHT = ["#475569", "#2563eb", "#7c3aed", "#be123c", "#a16207", "#047857", "#0f766e", "#c2410c"];
const dark = matchMedia("(prefers-color-scheme: dark)");
function toneIndex(path) {
  let hash = 2166136261;
  for (const b of new TextEncoder().encode(path)) hash = Math.imul(hash ^ b, 16777619) >>> 0;
  return hash % 8;
}
function tile(project) {
  const index = project ? toneIndex(project.path || project.name) : 6;
  const tone = (dark.matches ? TONES_DARK : TONES_LIGHT)[index];
  return h("span", { class: "tile", style: { "--tone": tone } }, (project?.name || "Home").trim()[0]?.toUpperCase() || "?");
}

const net = { online: true, listeners: new Set() };
function setOnline(online) {
  if (net.online === online) return;
  net.online = online;
  net.listeners.forEach(fn => fn(online));
}

class ApiError extends Error {}

// Bound stalled connections even when the relay cannot deliver its own timeout.
const REQUEST_TIMEOUT = 40000;

// Delivery is unknown after a network or relay failure, unlike a Mac's explicit refusal.
class LostError extends Error {}

async function post(path, body = {}) {
  let res;
  try {
    res = await fetch(path, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body), signal: AbortSignal.timeout(REQUEST_TIMEOUT) });
  } catch {
    setOnline(false);
    throw new LostError("Can't reach the relay");
  }
  setOnline(true);
  const data = await res.json().catch(() => null);
  if (res.status === 401 && !path.startsWith("/auth/")) { showSignIn(); throw new ApiError("Sign in first"); }
  // A proxy in front of the relay answers these without a body, e.g. while the relay restarts.
  if (!res.ok && data?.error == null && [502, 503, 504].includes(res.status)) throw new LostError("Can't reach the relay");
  if (!res.ok) throw new ApiError(data?.error || `HTTP ${res.status}`);
  if (data == null) throw new LostError("Can't reach the relay");
  return data;
}
let links = new Map();
async function loadLinks() { links = new Map((await Seal.links()).map(l => [l.machine, l])); }
const NOT_LINKED = "This phone can't open this computer's chats yet. Open Piron's Settings → Phone on it, choose Link phone, and scan the QR code or copy the link.";

// Reuse operation ids across retries so a lost reply cannot repeat a mutation.
const ONCE = new Set(["send_message", "create_chat", "respond_to_input", "edit_queued_message", "delete_queued_message", "steer_queued_message", "resume_queue"]);
const ONCE_PATIENCE = 3 * 60_000;
const NOT_CONNECTED = "this Mac is offline";
const BUSY = "this Mac is busy; try again";
const RETRY = new Set([NOT_CONNECTED, "this Mac went offline", "this Mac didn't answer in time", BUSY]);

async function call(machine, tool, args = {}) {
  if (!ONCE.has(tool)) {
    const reply = await callSealed(machine, { tool, args });
    if (reply.pending) throw new ApiError("The Mac didn't answer in time");
    return reply.ok;
  }
  const op = crypto.randomUUID();
  const until = Date.now() + ONCE_PATIENCE;
  for (let tries = 0, reached = false; ; tries++) {
    try {
      const reply = await callSealed(machine, { tool, args, op });
      if (!reply.pending) return reply.ok;
      reached = true;
    } catch (e) {
      const never = !reached && e.message === NOT_CONNECTED;
      if (!(e instanceof LostError) || never || Date.now() > until) throw e;
      if (e.message !== BUSY) reached = true;
    }
    if (Date.now() > until) throw new ApiError("The Mac is still on it. Check the chat in a moment.");
    await new Promise(r => setTimeout(r, Math.min(500 * 2 ** tries, 8000)));
  }
}

// Keep relay/network failures (LostError) separate from authenticated Mac refusals (ApiError).
async function callSealed(machine, call) {
  const link = links.get(machine);
  if (!link) throw new ApiError(NOT_LINKED);
  const { data, nonce } = await Seal.seal(link.key, Seal.aad.call(), JSON.stringify(call));
  let sealed;
  try {
    ({ sealed } = await post(`/api/call/${encodeURIComponent(machine)}`, { phone: link.phone, data }));
  } catch (e) {
    throw RETRY.has(e.message) ? new LostError(e.message) : e;
  }
  const reply = JSON.parse(await Seal.open(link.key, Seal.aad.reply(nonce), sealed));
  if ("error" in reply) throw new ApiError(reply.error);
  return reply;
}

function chatStream(machine, chat) {
  return async () => {
    const link = links.get(machine);
    if (!link) throw new ApiError(NOT_LINKED);
    const { data, nonce } = await Seal.seal(link.key, Seal.aad.watch(), JSON.stringify({ chat }));
    let n = 0;
    return {
      path: `/api/watch/${encodeURIComponent(machine)}?phone=${encodeURIComponent(link.phone)}&data=${data}`,
      // The relay's own errors, like an offline Mac, aren't sealed.
      decode: async event => (event.error ? event : JSON.parse(await Seal.open(link.key, Seal.aad.frame(nonce, n++), event.sealed))),
    };
  };
}

// Never overlap refreshes: a late result must not overwrite newer state.
function poller(fn, interval) {
  let timer = null, stopped = false, failures = 0, running = false, again = false;
  const tick = async () => {
    if (running) { again = true; return; }
    clearTimeout(timer);
    if (stopped) return;
    running = true;
    try {
      do {
        again = false;
        if (!document.hidden) {
          try { await fn(); failures = 0; } catch (e) { failures++; if (failures === 1) console.warn(e); }
        }
      } while (again && !stopped);
    } finally {
      running = false;
      if (!stopped) timer = setTimeout(tick, Math.min(interval() * 2 ** Math.min(failures, 3), 20000));
    }
  };
  const wake = () => { if (!document.hidden) tick(); };
  document.addEventListener("visibilitychange", wake);
  tick();
  return { now: tick, stop() { stopped = true; clearTimeout(timer); document.removeEventListener("visibilitychange", wake); } };
}

const STALL_TIMEOUT = 40000;

function eventStream(connect, onEvent, onDown) {
  let ctl = null, timer = null, stopped = false, failures = 0;
  const open = async () => {
    clearTimeout(timer);
    if (stopped || document.hidden || ctl) return;
    const mine = ctl = new AbortController();
    let stall = null, refused = false;
    const alive = () => { clearTimeout(stall); stall = setTimeout(() => mine.abort(), STALL_TIMEOUT); };
    try {
      let stream;
      try { stream = await connect(); }
      catch (e) { refused = true; onDown(e.message); return; }
      const { path, decode } = stream;
      alive();
      const res = await fetch(path, { signal: mine.signal, headers: { Accept: "text/event-stream" } });
      setOnline(true);
      if (res.status === 401) { stopped = true; showSignIn(); return; }
      if (!res.ok) {
        refused = true;
        const data = await res.json().catch(() => null);
        onDown(data?.error || `HTTP ${res.status}`);
        return;
      }
      onDown(null);
      failures = 0;
      const reader = res.body.pipeThrough(new TextDecoderStream()).getReader();
      let buffer = "";
      for (;;) {
        const { value, done } = await reader.read();
        if (done) break;
        alive();
        buffer += value;
        let end;
        while ((end = buffer.indexOf("\n\n")) >= 0) {
          const data = buffer.slice(0, end).split("\n").filter(l => l.startsWith("data:")).map(l => l.slice(5).trimStart()).join("\n");
          buffer = buffer.slice(end + 2);
          if (data) onEvent(await decode(JSON.parse(data)));
        }
      }
    } catch (e) {
      if (e.name !== "AbortError") { refused = true; setOnline(false); }
    } finally {
      clearTimeout(stall);
      if (ctl === mine) ctl = null;
      if (refused) failures++;
      if (!stopped) timer = setTimeout(open, refused ? Math.min(1000 * 2 ** Math.min(failures, 4), 15000) : 300);
    }
  };
  const wake = () => (document.hidden ? ctl?.abort() : open());
  document.addEventListener("visibilitychange", wake);
  open();
  return {
    now: open,
    stop() { stopped = true; clearTimeout(timer); ctl?.abort(); document.removeEventListener("visibilitychange", wake); },
  };
}

const store = { machines: null, chats: null, loaded: new Set(), failed: new Set() };
const machineName = id => store.machines?.find(m => m.id === id)?.name || "Mac";
const severalMacs = () => (store.machines?.length || 0) > 1;

const macState = m => !m.status.online ? "offline" : links.has(m.id) ? "ready" : "unlinked";
const stateText = m => ({ ready: versions(m), offline: "Offline", unlinked: "Not linked on this phone" })[macState(m)];
const ready = () => (store.machines || []).filter(m => macState(m) === "ready");
const versions = m => `Piron ${m.status.version}`;
function batteryText(m) {
  const b = m.status.battery;
  if (!b) return null;
  const state = { charging: ", charging", plugged: ", plugged in" }[b.state] || "";
  return `Battery ${b.percent}%${state}`;
}
const withBattery = (m, text) => [text, batteryText(m)].filter(Boolean).join(" · ");

function selectedMac() {
  const machines = store.machines || [];
  return machines.find(m => m.id === localStorage.getItem("piron.mac")) || ready()[0] || machines[0] || null;
}

function macNote(m) {
  if (macState(m) === "offline") {
    return h("div", { class: "offline-note" }, h("span", {}, h("b", {}, `${m.name} is offline.`),
      " It may be asleep, or its engine isn't running: open Piron on it."));
  }
  if (macState(m) === "unlinked") {
    return h("div", { class: "offline-note" },
      h("span", {}, NOT_LINKED),
      h("button", { class: "btn", onclick: pasteLinkSheet }, "Paste link"));
  }
  if (store.failed.has(m.id)) {
    return h("div", { class: "offline-note" }, h("span", {}, h("b", {}, `${m.name} isn't answering.`), " Retrying…"));
  }
  return null;
}

async function loadMachines() {
  store.machines = (await post("/api/machines")).machines;
}

// Only a Mac's newest load may land: an answer that was slow must not replace a newer one.
const listing = new Map();
async function loadChats(m) {
  if (!m) { store.chats = []; return; }
  let fresh = [];
  if (macState(m) === "ready") {
    const mine = {};
    listing.set(m.id, mine);
    let chats;
    try {
      ({ chats } = await call(m.id, "list_chats", { limit: 200 }));
    } catch (e) {
      if (listing.get(m.id) === mine) store.failed.add(m.id);
      throw e;
    }
    if (listing.get(m.id) !== mine) return;
    fresh = chats.map(c => ({ ...c, machine: m.id }));
  }
  store.failed.delete(m.id);
  const when = c => Date.parse(c.lastMessageAt || c.createdAt) || 0;
  store.chats = [...(store.chats || []).filter(c => c.machine !== m.id), ...fresh].sort((a, b) => when(b) - when(a));
  store.loaded.add(m.id);
  seen.prime(fresh);
}

// A notice is sent once the chat settles, so the list need not wait for its next poll.
const NOTICE_STATUS = { finished: "idle", failed: "errored", interrupted: "interrupted", input: "awaitingInput" };
function settle(notice) {
  const chat = store.chats?.find(c => c.machine === notice.machine && c.id === notice.chat);
  if (chat && NOTICE_STATUS[notice.kind]) chat.status = NOTICE_STATUS[notice.kind];
}

const seen = {
  map: JSON.parse(localStorage.getItem("piron.seen") || "null"),
  save() { localStorage.setItem("piron.seen", JSON.stringify(this.map)); },
  prime(chats) {
    this.map ||= {};
    let changed = false;
    for (const c of chats) if (!(c.id in this.map)) { this.map[c.id] = c.lastMessageAt; changed = true; }
    if (changed) this.save();
  },
  mark(chat) {
    if (!this.map || !chat?.lastMessageAt || this.map[chat.id] === chat.lastMessageAt) return;
    this.map[chat.id] = chat.lastMessageAt;
    this.save();
  },
  unseen(chat) {
    const at = this.map?.[chat.id];
    return !!at && !!chat.lastMessageAt && Date.parse(chat.lastMessageAt) > Date.parse(at);
  },
};

const { b64 } = Seal;

async function createPasskey(pair) {
  const { flow, options } = await post("/auth/register/start", { pair });
  const o = options.publicKey;
  o.challenge = b64.decode(o.challenge);
  o.user.id = b64.decode(o.user.id);
  o.excludeCredentials = (o.excludeCredentials || []).map(c => ({ ...c, id: b64.decode(c.id) }));
  const cred = await navigator.credentials.create({ publicKey: o });
  await post("/auth/register/finish", { flow, credential: {
    id: cred.id, rawId: b64.encode(cred.rawId), type: cred.type,
    response: {
      clientDataJSON: b64.encode(cred.response.clientDataJSON),
      attestationObject: b64.encode(cred.response.attestationObject),
      transports: cred.response.getTransports?.() || [],
    },
    extensions: cred.getClientExtensionResults(),
  } });
}

async function signInWithPasskey() {
  const { flow, options } = await post("/auth/login/start");
  const o = options.publicKey;
  o.challenge = b64.decode(o.challenge);
  o.allowCredentials = (o.allowCredentials || []).map(c => ({ ...c, id: b64.decode(c.id) }));
  const cred = await navigator.credentials.get({ publicKey: o });
  const r = cred.response;
  await post("/auth/login/finish", { flow, credential: {
    id: cred.id, rawId: b64.encode(cred.rawId), type: cred.type,
    response: {
      clientDataJSON: b64.encode(r.clientDataJSON),
      authenticatorData: b64.encode(r.authenticatorData),
      signature: b64.encode(r.signature),
      userHandle: r.userHandle ? b64.encode(r.userHandle) : null,
    },
    extensions: cred.getClientExtensionResults(),
  } });
}

function highlight(code, lang) {
  lang = (lang || "").toLowerCase();
  if (!lang || !window.hljs?.getLanguage(lang)) return esc(code);
  return hljs.highlight(code, { language: lang, ignoreIllegals: true }).value;
}

function inline(text) {
  // Code spans first, so their contents stay literal.
  const codes = [];
  let s = text.replace(/`([^`]+)`/g, (_, c) => `\u0000${codes.push(c) - 1}\u0000`);
  s = esc(s)
    .replace(/\[([^\]]+)\]\(((?:https?:\/\/|#)[^)\s]*)\)/g, '<a href="$2" target="_blank" rel="noopener">$1</a>')
    .replace(/(^|[\s(])(https?:\/\/[^\s<)]*[^\s<).,;:!?])/g, '$1<a href="$2" target="_blank" rel="noopener">$2</a>')
    .replace(/\*\*(.+?)\*\*/g, "<strong>$1</strong>")
    .replace(/(^|[^\w*])\*(?!\s)(.+?)(?<!\s)\*(?!\w)/g, "$1<em>$2</em>")
    .replace(/~~(.+?)~~/g, "<del>$1</del>")
    .replace(/^\[( |x|X)\] /, (_, x) => (x === " " ? "☐ " : "☑ "));
  return s.replace(/\u0000(\d+)\u0000/g, (_, n) => `<code>${esc(codes[n])}</code>`);
}

function markdownBody(src) {
  const body = h("div", { class: "md", html: markdown(src) });
  if (!src?.includes("$")) return body;
  const walker = document.createTreeWalker(body, window.NodeFilter.SHOW_TEXT);
  const nodes = [];
  while (walker.nextNode()) nodes.push(walker.currentNode);
  for (const node of nodes) {
    if (node.parentElement.closest("a, code, pre")) continue;
    const text = node.textContent;
    const fragment = document.createDocumentFragment();
    let at = 0;
    for (const match of text.matchAll(/(^|\s)\$([\p{L}][\p{L}\p{N}_:-]*)/gu)) {
      const name = match[2].replace(/:+$/, "");
      const start = match.index + match[1].length;
      const end = start + 1 + name.length;
      fragment.append(text.slice(at, start), h("span", { class: "skill-mention" }, text.slice(start, end)));
      at = end;
    }
    if (at) {
      fragment.append(text.slice(at));
      node.replaceWith(fragment);
    }
  }
  return body;
}

const indentOf = line => line.match(/^\s*/)[0].replace(/\t/g, "    ").length;
const LIST_ITEM = /^(\s*)([-*+]|\d+[.)])\s+(.*)$/;
const TABLE_RULE = /^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)*\|?\s*$/;
const startsBlock = (line, next) =>
  /^\s*(```|~~~)/.test(line) || /^#{1,6}\s/.test(line) || /^\s*>/.test(line) || LIST_ITEM.test(line) ||
  (line.includes("|") && next != null && TABLE_RULE.test(next));

function codeBlock(code, lang) {
  return `<div class="code"><div class="head"><span>${esc(lang || "")}</span>` +
    `<button class="copy" data-copy>${icon("copy").outerHTML}<span>Copy</span></button></div>` +
    `<pre><code>${highlight(code, lang)}</code></pre></div>`;
}

function markdown(src) {
  const lines = (src || "").replace(/\r/g, "").split("\n");
  const out = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    let m;
    if ((m = line.match(/^\s*(```+|~~~+)\s*([\w+#.-]*)/))) {
      const fence = m[1], code = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith(fence)) code.push(lines[i++]);
      i++;
      out.push(codeBlock(code.join("\n"), m[2]));
    } else if (!line.trim()) {
      i++;
    } else if ((m = line.match(/^(#{1,6})\s+(.*?)\s*#*$/))) {
      const level = Math.min(m[1].length + 1, 4);
      out.push(`<h${level}>${inline(m[2])}</h${level}>`);
      i++;
    } else if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(line)) {
      out.push("<hr>");
      i++;
    } else if (/^\s*>/.test(line)) {
      const quote = [];
      while (i < lines.length && /^\s*>/.test(lines[i])) quote.push(lines[i++].replace(/^\s*>\s?/, ""));
      out.push(`<blockquote>${markdown(quote.join("\n"))}</blockquote>`);
    } else if (line.includes("|") && TABLE_RULE.test(lines[i + 1] || "")) {
      const cells = l => l.trim().replace(/^\||\|$/g, "").split("|").map(c => inline(c.trim()));
      const head = cells(line);
      i += 2;
      const rows = [];
      while (i < lines.length && lines[i].includes("|") && lines[i].trim()) rows.push(cells(lines[i++]));
      out.push(`<div class="table"><table><thead><tr>${head.map(c => `<th>${c}</th>`).join("")}</tr></thead><tbody>` +
        rows.map(r => `<tr>${r.map(c => `<td>${c}</td>`).join("")}</tr>`).join("") + "</tbody></table></div>");
    } else if (LIST_ITEM.test(line)) {
      const [html, next] = list(lines, i);
      out.push(html);
      i = next;
    } else {
      const para = [];
      while (i < lines.length && lines[i].trim() && (!para.length || !startsBlock(lines[i], lines[i + 1]))) para.push(lines[i++]);
      out.push(`<p>${para.map(l => inline(l.trim())).join("<br>")}</p>`);
    }
  }
  return out.join("");
}

function list(lines, start) {
  const base = indentOf(lines[start]);
  const first = lines[start].match(LIST_ITEM)[2];
  const ordered = /\d/.test(first);
  const sameKind = m => /\d/.test(m[2]) === ordered;
  const items = [];
  let i = start;
  while (i < lines.length) {
    const line = lines[i];
    if (!line.trim()) {
      const next = lines[i + 1];
      const nm = next?.match(LIST_ITEM);
      if (next != null && next.trim() && (indentOf(next) > base || (nm && sameKind(nm) && indentOf(next) === base))) { i++; continue; }
      break;
    }
    const m = line.match(LIST_ITEM);
    const ind = indentOf(line);
    if (m && ind <= base + 1 && !sameKind(m)) break;
    if (m && ind <= base + 1) items.push({ text: [m[3]], sub: [] });
    else if (ind > base && items.length) {
      const item = items[items.length - 1];
      if (!item.sub.length && !LIST_ITEM.test(line) && !/^\s*(```|~~~)/.test(line)) item.text.push(line.trim());
      else item.sub.push(line);
    } else break;
    i++;
  }
  const tag = ordered ? "ol" : "ul";
  const body = items.map(item => {
    let sub = "";
    if (item.sub.length) {
      const cut = Math.min(...item.sub.filter(l => l.trim()).map(indentOf));
      sub = markdown(item.sub.map(l => l.slice(Math.min(cut, indentOf(l)))).join("\n"));
    }
    return `<li>${inline(item.text.join(" "))}${sub}</li>`;
  }).join("");
  const from = ordered ? parseInt(first, 10) : 1;
  return [`<${tag}${from !== 1 ? ` start="${from}"` : ""}>${body}</${tag}>`, i];
}

document.addEventListener("click", async e => {
  const btn = e.target.closest("[data-copy]");
  if (!btn) return;
  const code = btn.closest(".code")?.querySelector("pre")?.textContent ?? btn.dataset.copy;
  await copyText(code);
  const label = btn.querySelector("span");
  if (label) { label.textContent = "Copied"; setTimeout(() => (label.textContent = "Copy"), 1400); }
});

async function copyText(text) {
  try { await navigator.clipboard.writeText(text); }
  catch {
    const area = h("textarea", { style: { position: "fixed", opacity: "0" } });
    area.value = text;
    document.body.append(area);
    area.select();
    document.execCommand("copy");
    area.remove();
  }
  haptic();
}

const POLISH_TIMEOUT = 20000;

const TOAST_GLYPH = {
  done: ["check", "var(--tone-done)"], finished: ["check", "var(--tone-done)"], input: ["dot", "var(--tone-input)"],
  error: ["dot", "var(--tone-failed)"], failed: ["dot", "var(--tone-failed)"], interrupted: ["dot", "var(--tone-failed)"], info: ["dot", "var(--tertiary)"], test: ["dot", "var(--accent)"],
};

function toast({ title, body = "", kind = "info", onclick, timeout = 3800 }) {
  const [g, color] = TOAST_GLYPH[kind] || TOAST_GLYPH.info;
  const el = h("div", { class: "toast glass", onclick: () => { onclick?.(); dismiss(); } },
    glyph(g, color), h("div", {}, h("div", { class: "tt" }, title), body && h("div", { class: "tb" }, body)));
  const dismiss = () => { el.style.animation = ""; el.classList.add("out"); setTimeout(() => el.remove(), 260); };
  $("#toasts").append(el);
  if ($("#toasts").children.length > 3) $("#toasts").firstChild.remove();
  setTimeout(dismiss, timeout);
}

let openSheetClose = null;
function openOverlay(panel, { delay, keepFirst = false, onClose, build }) {
  // The new overlay takes the open one's history entry, so Back still closes one.
  const replacing = Boolean(openSheetClose);
  openSheetClose?.(true);
  const root = $("#sheet-root");
  const scrim = h("div", { class: "scrim", onclick: () => close() });
  let closed = false;
  const close = (fromHistory = false) => {
    if (closed) return;
    closed = true;
    openSheetClose = null;
    onClose?.();
    for (const el of [scrim, panel]) { el.style.animation = ""; el.classList.add("out"); }
    setTimeout(() => { scrim.remove(); panel.remove(); }, delay);
    if (!fromHistory && history.state?.sheet) history.back();
  };
  const fill = content => {
    const items = [content].flat().filter(c => c != null && c !== false);
    panel.replaceChildren(...(keepFirst ? [panel.firstChild, ...items] : items));
  };
  fill(build(close, fill));
  root.append(scrim, panel);
  if (replacing) history.replaceState({ sheet: true }, "");
  else history.pushState({ sheet: true }, "");
  openSheetClose = close;
  return close;
}
function sheet(build) {
  const panel = h("div", { class: "sheet glass", role: "dialog" }, h("div", { class: "grab" }));
  const close = openOverlay(panel, { delay: 230, keepFirst: true, build });
  let startY = null;
  panel.addEventListener("touchstart", e => { if (panel.scrollTop <= 0) startY = e.touches[0].clientY; }, { passive: true });
  panel.addEventListener("touchmove", e => {
    if (startY == null) return;
    panel.style.transform = `translateY(${Math.max(0, e.touches[0].clientY - startY)}px)`;
  }, { passive: true });
  panel.addEventListener("touchend", e => {
    if (startY == null) return;
    const dy = e.changedTouches[0].clientY - startY;
    startY = null;
    panel.style.transition = "transform .3s var(--ease)";
    panel.style.transform = "";
    setTimeout(() => (panel.style.transition = ""), 300);
    if (dy > 110) close();
  });
  return close;
}
function popover(anchor, cls, build) {
  const panel = h("div", { class: `${cls} glass`, role: "dialog" });
  const rect = anchor?.getBoundingClientRect?.();
  if (rect && rect.height > 0 && window.innerHeight > 0) {
    panel.style.bottom = `${Math.max(12, Math.round(window.innerHeight - rect.top + 8))}px`;
    const width = Math.min(296, window.innerWidth - 24);
    const left = Math.max(12, Math.min(rect.left, window.innerWidth - width - 12));
    panel.style.left = `${Math.round(left)}px`;
    panel.style.right = "auto";
    panel.style.margin = "0";
  }
  const onKey = e => { if (e.key === "Escape") close(); };
  const close = openOverlay(panel, { delay: 180, onClose: () => window.removeEventListener("keydown", onKey), build });
  window.addEventListener("keydown", onKey);
  return close;
}
window.addEventListener("popstate", () => openSheetClose?.(true));

function itemRow({ iconName, lead, label, sub, value, onclick, cls = "", extra }) {
  return h(onclick ? "button" : "div", { class: `item-row ${cls}`, onclick },
    lead || (iconName && icon(iconName)), h("div", { class: "label" }, label, sub && h("div", { class: "sub" }, sub)),
    value != null && h("span", { class: "value" }, value), extra);
}

let current = null;

const safeDecode = s => { try { return decodeURIComponent(s); } catch { return s; } };

function route() {
  const hash = location.hash || "#/";
  const parts = hash.split("/").map(safeDecode);
  const previous = current;
  let view;
  const fromList = previous?.kind === "list" || (previous?.kind === "new" && previous.fromList);
  if (parts[1] === "pair") view = pairView(parts[2], parts[3]);
  else if (parts[1] === "new") view = chatView(null, null, fromList);
  else if (parts[1] === "m" && parts[3] === "chat" && parts[5] === "details") view = detailsView(parts[2], parts[4], !!previous, previous?.fromList ?? previous?.chatFromList);
  else if (parts[1] === "m" && parts[3] === "chat" && parts[5] === "changes") view = changesView(parts[2], parts[4], parts[6], !!previous, previous?.fromList ?? previous?.chatFromList);
  else if (parts[1] === "m" && parts[3] === "chat") view = chatView(parts[2], parts[4], ["changes", "details"].includes(previous?.kind) ? previous.chatFromList : fromList);
  else view = listView();
  current = view;
  if (previous) {
    previous.destroy();
    previous.el.classList.add("leave");
    setTimeout(() => previous.el.remove(), 220);
    view.el.classList.add("enter");
    if (view.kind === "list" || (view.kind === "chat" && ["changes", "details"].includes(previous.kind))) view.el.classList.add("back");
  }
  $("#app").append(view.el);
  view.mounted?.();
}
window.addEventListener("hashchange", route);
  // Chrome may stop blurring behind glass while a completed entry animation is retained.
document.addEventListener("animationend", ({ target: el }) => {
  if (el.classList.contains("out") || el.classList.contains("leave")) return;
  if (el.classList.contains("enter")) el.classList.remove("enter", "back");
  else if (el.classList.contains("new")) el.classList.remove("new");
  else if (el.matches(".sheet, .scrim, .toast")) el.style.animation = "none";
});
const go = hash => { if (location.hash !== hash) location.hash = hash; };
const chatHash = (machine, chat) => `#/m/${encodeURIComponent(machine)}/chat/${encodeURIComponent(chat)}`;

function showSignIn(hasPasskey) {
  if (current?.kind === "signin") return;
  current?.destroy();
  $("#app").replaceChildren();
  current = signInView(hasPasskey);
  $("#app").append(current.el);
}

function offlineBanner(text = "Can't reach the relay. Retrying…") {
  const el = h("div", { class: "offline glass hide" }, icon("alert"), text);
  const show = online => el.classList.toggle("hide", online);
  net.listeners.add(show);
  show(net.online);
  return { el, stop: () => net.listeners.delete(show) };
}

function solidOnScroll(scroll, bar, at = 8) {
  const update = () => bar.classList.toggle("solid", scroll.scrollTop > at);
  scroll.addEventListener("scroll", update, { passive: true });
  return update;
}

const isStandalone = () => matchMedia("(display-mode: standalone)").matches || navigator.standalone === true;
const isIOS = () => /iPhone|iPad|iPod/i.test(navigator.userAgent || "") || (/Macintosh/i.test(navigator.userAgent || "") && navigator.maxTouchPoints > 1);
const INSTALL_DISMISSED = "piron.installDismissed";
let installPrompt = null;
const installListeners = new Set();
const notifyInstall = () => installListeners.forEach(fn => fn());
window.addEventListener("beforeinstallprompt", e => {
  e.preventDefault();
  installPrompt = e;
  notifyInstall();
});
window.addEventListener("appinstalled", () => {
  installPrompt = null;
  localStorage.setItem?.(INSTALL_DISMISSED, "1");
  notifyInstall();
});
async function promptInstall() {
  if (!installPrompt) return false;
  const event = installPrompt;
  installPrompt = null;
  notifyInstall();
  await event.prompt();
  const choice = await event.userChoice.catch(() => null);
  if (choice?.outcome === "accepted") {
    localStorage.setItem?.(INSTALL_DISMISSED, "1");
    return true;
  }
  return false;
}

function installBanner() {
  const el = h("div", { class: "install-banner hide" });
  const render = () => {
    const dismissed = localStorage.getItem?.(INSTALL_DISMISSED) === "1";
    if (isStandalone() || dismissed || (!installPrompt && !isIOS())) {
      el.classList.add("hide");
      el.replaceChildren();
      return;
    }
    el.classList.remove("hide");
    const dismiss = h("button", { class: "dismiss", "aria-label": "Dismiss", onclick: () => {
      haptic(4);
      localStorage.setItem?.(INSTALL_DISMISSED, "1");
      render();
    } }, icon("close"));
    if (installPrompt) {
      el.replaceChildren(
        h("img", { src: "/icon-192.png", alt: "" }),
        h("div", { class: "copy" },
          h("div", { class: "title" }, "Install Piron app"),
          h("div", { class: "sub" }, "Open from your home screen without browser tabs.")),
        h("button", { class: "btn solid", onclick: async () => { haptic(8); await promptInstall(); render(); } }, "Install"),
        dismiss,
      );
    } else {
      el.replaceChildren(
        h("img", { src: "/icon-192.png", alt: "" }),
        h("div", { class: "copy" },
          h("div", { class: "title" }, "Add Piron to Home Screen"),
          h("div", { class: "sub" }, "Tap Share, then Add to Home Screen for full-screen mode and notifications.")),
        dismiss,
      );
    }
  };
  installListeners.add(render);
  render();
  return { el, stop: () => installListeners.delete(render) };
}

function parsePairLink(raw) {
  const value = (raw || "").trim();
  if (!value) throw new Error("Paste the pairing link from Piron's Settings.");
  let hash = value;
  if (/^https?:\/\//i.test(value)) {
    let url;
    try { url = new URL(value); } catch { throw new Error("That doesn't look like a Piron pairing link."); }
    if (url.origin !== location.origin) throw new Error(`This link is for ${url.host}, not ${location.host}.`);
    hash = url.hash;
  }
  const idx = hash.indexOf("#/pair/");
  if (idx < 0) throw new Error("That doesn't look like a Piron pairing link.");
  const parts = hash.slice(idx + 2).split("/").map(decodeURIComponent);
  if (parts[0] !== "pair" || !parts[1] || !parts[2]) {
    throw new Error("The pairing link is incomplete. Copy it again from Piron's Settings.");
  }
  return { code: parts[1], secret: parts[2] };
}

function pasteLinkSheet() {
  haptic(5);
  sheet(close => {
    const input = h("input", {
      class: "field",
      type: "url",
      placeholder: "Paste pairing link…",
      autocomplete: "off",
      autocapitalize: "off",
      spellcheck: "false",
    });
    const submit = () => {
      try {
        const { code, secret } = parsePairLink(input.value);
        close();
        go(`#/pair/${encodeURIComponent(code)}/${encodeURIComponent(secret)}`);
      } catch (e) {
        toast({ title: "Couldn't use that link", body: e.message, kind: "error", timeout: 5000 });
      }
    };
    input.addEventListener("keydown", e => { if (e.key === "Enter") { e.preventDefault(); submit(); } });
    setTimeout(() => input.focus(), 50);
    return [
      h("h2", {}, "Link a computer"),
      h("div", { class: "note" }, "In Piron Settings → Phone on your computer, click Link phone, then Copy link and paste it below."),
      input,
      h("button", { class: "btn solid full", onclick: submit }, "Link"),
    ];
  });
}

const LINK_HINT = "On your computer, open Piron's Settings → Phone, choose Link phone, and scan the QR code or copy the link.";

function signInView(hasPasskey = true) {
  const btn = h("button", { class: "btn solid" }, icon("key"), "Sign in with passkey");
  const paste = h("button", { class: "btn", onclick: pasteLinkSheet }, "Paste a pairing link");
  const actions = h("div", { class: "pair-actions" }, hasPasskey && btn, paste);
  const el = h("div", { class: "view" }, h("div", { class: "signin" },
    h("img", { src: "/icon-192.png", alt: "" }),
    h("h1", {}, "Piron"),
    h("p", {}, hasPasskey ? "Your pi chats, from anywhere." : LINK_HINT),
    actions,
    hasPasskey && h("div", { class: "pair-tip" }, "First time? ", LINK_HINT)));
  btn.addEventListener("click", async () => {
    btn.disabled = true;
    try {
      await signInWithPasskey();
      haptic(10);
      location.hash = "#/";
      route();
    } catch (e) {
      if (e.name !== "NotAllowedError") toast({ title: "Couldn't sign in", body: e.message, kind: "error", timeout: 6000 });
    } finally { btn.disabled = false; }
  });
  return { kind: "signin", el, destroy() {} };
}

function pairView(code, secret) {
  const text = h("p", {}, "Checking the code…");
  const actions = h("div", { class: "pair-actions" });
  const tip = h("div", { class: "pair-tip hide" });
  const el = h("div", { class: "view" }, h("div", { class: "signin" },
    h("img", { src: "/icon-192.png", alt: "" }),
    h("h1", {}, "Link this phone"), text, actions, tip));
  const done = async machine => {
    text.textContent = `Connecting to ${machine.name}…`;
    actions.replaceChildren();
    tip.classList.add("hide");
    for (let i = 0; i < 20; i++) {
      const { machines } = await post("/api/machines");
      if (machines.find(m => m.id === machine.id)?.status.online) break;
      await new Promise(r => setTimeout(r, 500));
    }
    haptic(10);
    toast({ title: `Linked to ${machine.name}`, kind: "done", timeout: 2600 });
    // Replace the pairing page, so Back doesn't claim a spent code again.
    history.replaceState(null, "", "#/");
    route();
  };
  const claim = async () => {
    const { machine } = await post("/api/pair/claim", { code });
    await Seal.link(machine.id, secret);
    await loadLinks();
    refreshPush();
    await done(machine);
  };
  const failed = (title, e) => {
    if (e.name !== "NotAllowedError") toast({ title, body: e.message, kind: "error", timeout: 6000 });
  };
  const button = (label, solid, run, title) => {
    const btn = h("button", { class: solid ? "btn solid" : "btn" }, icon("key"), label);
    btn.addEventListener("click", async () => {
      for (const b of actions.querySelectorAll("button")) b.disabled = true;
      try { await run(); await claim(); }
      catch (e) { failed(title, e); }
      finally { for (const b of actions.querySelectorAll("button")) b.disabled = false; }
    });
    return btn;
  };
  (async () => {
    if (!secret) {
      text.textContent = "This code is from an older Piron. Update Piron on your computer, then link again.";
      return;
    }
    let info;
    try { info = await post("/auth/pair", { code }); }
    catch (e) {
      text.textContent = `This code doesn't work anymore. ${LINK_HINT}`;
      return;
    }
    if (info.signedIn) {
      text.textContent = `Linking to ${info.name}…`;
      try { await claim(); } catch (e) { failed("Couldn't link", e); text.textContent = e.message; }
      return;
    }
    if (info.known) {
      text.textContent = `Link this phone to ${info.name}. Sign in with your passkey, or create a new passkey if this device doesn't have one.`;
      if (info.hasPasskey) actions.append(button("Sign in with passkey", true, signInWithPasskey, "Couldn't sign in"));
      actions.append(button("Create a passkey", !info.hasPasskey, () => createPasskey(code), "Couldn't create the passkey"));
    } else {
      text.textContent = `Use Piron on ${info.name} from this phone. A passkey keeps your account signed in; your password manager saves it.`;
      actions.append(button("Create a passkey", true, () => createPasskey(code), "Couldn't create the passkey"));
      if (info.hasPasskey) actions.append(button("Sign in with existing passkey", false, signInWithPasskey, "Couldn't sign in"));
    }
    if (isIOS() && !isStandalone()) {
      tip.textContent = "Using iPhone? Add Piron to your Home Screen first (Share → Add to Home Screen), then open it from your Home Screen and tap Paste a pairing link so keys and notifications stay in the app.";
      tip.classList.remove("hide");
    }
  })();
  return { kind: "pair", el, destroy() {} };
}

const listState = { query: "", filter: "all", scroll: 0 };

const RECENT_MS = 15 * 60 * 1000;
const FILTERS = [
  { id: "all", label: "All", keeps: () => true, empty: "No chats yet" },
  { id: "working", label: "Working", keeps: c => statusOf(c) === "working", empty: "No chat is working" },
  { id: "done", label: "Done", keeps: c => statusOf(c) === "idle" && seen.unseen(c), empty: "No finished chats to look at" },
  { id: "recent", label: "Recent", keeps: c => Date.now() - Date.parse(c.lastMessageAt || c.createdAt) <= RECENT_MS,
    empty: "No chats active in the last 15 minutes" },
];
const collapsed = new Set(JSON.parse(localStorage.getItem("piron.collapsed") || "[]"));
const GROUP_CHATS = 5;
const shownMore = new Map();

function listView() {
  const bar = h("div", { class: "bar floating" }, h("div", { class: "bar-card" },
    h("div", { class: "circle" }),
    h("div", { class: "grow" }, h("div", { class: "t fade" }, "Chats")),
    h("button", { class: "circle glass", "aria-label": "New chat", onclick: () => { haptic(); go("#/new"); } }, icon("plus")),
    h("button", { class: "circle glass", "aria-label": "Settings", onclick: settingsSheet }, icon("more"))));
  const macs = h("div", { class: "macs" });
  const input = h("input", { type: "search", placeholder: "Search", value: listState.query, enterkeyhint: "search" });
  const filters = h("div", { class: "filters", role: "radiogroup", "aria-label": "Show" });
  const install = installBanner();
  const rows = h("div", {}, Array.from({ length: 7 }, () => h("div", { class: "skeleton" })));
  const scroll = h("div", { class: "scroll" },
    h("div", { class: "list-head" }, h("h1", {}, "Chats"), macs),
    h("label", { class: "search" }, icon("search"), input),
    filters, install.el, rows, h("div", { style: { height: "calc(var(--bottom) + 30px)" } }));
  const offline = offlineBanner();
  const el = h("div", { class: "view" }, scroll, bar, offline.el);
  const updateBar = solidOnScroll(scroll, bar, 40);
  scroll.addEventListener("scroll", () => (listState.scroll = scroll.scrollTop), { passive: true });
  input.addEventListener("input", () => { listState.query = input.value; draw(); });

  const known = new Map();
  const moreButtons = new Map();
  let painted = store.loaded.has(selectedMac()?.id);

  function row(c, withProject) {
    const s = statusOf(c), unseen = s === "idle" && seen.unseen(c);
    const sig = JSON.stringify([chatTitle(c), s, isStale(c), unseen, ago(c.lastMessageAt || c.createdAt), c.project?.id, c.model, withProject]);
    const old = known.get(c.machine + c.id);
    if (old?.sig === sig) return old.el;
    const corner = s === "working" ? [glyph("spin"), h("span", { style: { color: "var(--tone-working)" } }, isStale(c) ? "Offline?" : "Working")]
      : s === "awaitingInput" ? [glyph("dot", "var(--tone-input)"), h("span", { style: { color: "var(--tone-input)" } }, "Input")]
      : s === "errored" ? [glyph("dot", "var(--tone-failed)"), h("span", { style: { color: "var(--tone-failed)" } }, "Failed")]
      : s === "interrupted" ? [glyph("dot", "var(--tone-failed)"), h("span", { style: { color: "var(--tone-failed)" } }, "Interrupted")]
      : unseen ? [glyph("check", "var(--tone-done)"), h("span", { style: { color: "var(--tone-done)" } }, "Done")]
      : [ago(c.lastMessageAt || c.createdAt)];
    const el = h("a", { class: `row${unseen ? " unseen" : ""}${s !== "idle" ? " live" : ""}${old || !painted ? "" : " new"}`, href: chatHash(c.machine, c.id) },
      h("span", { class: "mark" }, modelMark(c.model)),
      h("span", { class: "title" }, chatTitle(c)),
      h("span", { class: "corner" }, corner),
      withProject && h("span", { class: "meta" }, h("span", {}, tile(c.project), c.project?.name || "No project")));
    el.addEventListener("click", () => haptic(5));
    known.set(c.machine + c.id, { sig, el });
    return el;
  }

  function section(key, project, items) {
    const live = items.some(c => statusOf(c) === "working");
    return h("button", { class: `section${collapsed.has(key) ? " collapsed" : ""}`, onclick: () => {
      collapsed.has(key) ? collapsed.delete(key) : collapsed.add(key);
      localStorage.setItem("piron.collapsed", JSON.stringify([...collapsed]));
      haptic(4);
      draw();
    } }, tile(project), h("span", { class: "name" }, project?.name || "No project"),
      h("span", { class: "n" }, items.length),
      live && glyph("spin"), icon("chevDown", "chev"));
  }

  function moreButton(key) {
    if (!moreButtons.has(key)) {
      moreButtons.set(key, h("button", { class: "more-row", onclick: () => {
        haptic(4);
        shownMore.set(key, (shownMore.get(key) || GROUP_CHATS) + GROUP_CHATS);
        draw();
      } }, "Show more"));
    }
    return moreButtons.get(key);
  }

  function pick(id) {
    if (id === selectedMac()?.id) return;
    haptic(5);
    localStorage.setItem("piron.mac", id);
    painted = store.loaded.has(id);
    known.clear();
    draw();
    scroll.scrollTop = 0;
    // The old poll may still wait on a slow Mac; the new one must not.
    poll.stop();
    poll = poller(refresh, () => 4000);
  }

  function draw() {
    const machines = store.machines;
    const sel = selectedMac();
    if (machines) {
      macs.replaceChildren(...machines.map(m => {
        const state = macState(m);
        const tone = state === "ready" ? "var(--tone-done)" : state === "offline" ? "var(--tertiary)" : "var(--tone-input)";
        return h("button", { class: `mac-tab${m === sel ? " on" : ""}`, "aria-pressed": String(m === sel), onclick: () => pick(m.id) },
          glyph("dot", tone), m.name);
      }));
    }
    if (!machines || (sel && !store.loaded.has(sel.id) && !store.failed.has(sel.id))) {
      if (!rows.querySelector(".skeleton")) rows.replaceChildren(...Array.from({ length: 7 }, () => h("div", { class: "skeleton" })));
      return;
    }
    filters.replaceChildren(...FILTERS.map(f => h("button", {
      class: f.id === listState.filter ? "on" : "", role: "radio", "aria-checked": String(f.id === listState.filter),
      onclick: () => { if (f.id === listState.filter) return; haptic(4); listState.filter = f.id; draw(); },
    }, f.label)));
    const filter = FILTERS.find(f => f.id === listState.filter);
    const all = (store.chats || []).filter(c => c.machine === sel?.id);
    const chats = all.filter(filter.keeps);
    const nodes = [];
    if (!machines.length) {
      nodes.push(h("div", { class: "empty" }, "No computers linked yet. Tap ", icon("more", ""), " to add one."));
    }
    const note = sel && macNote(sel);
    if (note) nodes.push(note);
    const q = listState.query.trim().toLowerCase();
    if (q) {
      const hits = chats.filter(c => `${chatTitle(c)} ${c.project?.name || ""} ${c.lastMessagePreview || ""}`.toLowerCase().includes(q));
      nodes.push(...hits.map(c => row(c, true)));
      if (!hits.length) nodes.push(h("div", { class: "empty" }, "No chats match your search"));
    } else {
      const groups = new Map();
      for (const c of chats) {
        const key = `${c.machine}/${c.project?.id || "home"}`;
        if (!groups.has(key)) groups.set(key, { project: c.project, items: [] });
        groups.get(key).items.push(c);
      }
      for (const [key, g] of groups) {
        nodes.push(section(key, g.project, g.items));
        if (collapsed.has(key)) continue;
        const limit = filter.id === "all" ? shownMore.get(key) || GROUP_CHATS : Infinity;
        nodes.push(...g.items.slice(0, limit).map(c => row(c, false)));
        if (g.items.length > limit) nodes.push(moreButton(key));
      }
      if (!chats.length && !note && machines.length) nodes.push(h("div", { class: "empty" }, all.length ? filter.empty : "No chats yet"));
    }
    reconcile(rows, nodes);
    painted = true;
  }

  // Show the Macs before waiting on one of them.
  const refresh = async () => {
    try { await loadMachines(); draw(); await loadChats(selectedMac()); } finally { draw(); }
  };
  let poll = poller(refresh, () => 4000);
  const redraw = () => { known.clear(); draw(); };
  dark.addEventListener("change", redraw);
  return {
    kind: "list",
    el,
    mounted() { draw(); scroll.scrollTop = listState.scroll; updateBar(); },
    refresh() { draw(); poll.now(); },
    destroy() { poll.stop(); offline.stop(); install.stop(); dark.removeEventListener("change", redraw); },
  };
}

const TOOL_VIEW = {
  bash: ["Run", "terminal"], read: ["Read", "read"], write: ["Write", "edit"], edit: ["Edit", "edit"],
  grep: ["Search", "search"], find: ["Glob", "search"], ls: ["List", "read"],
};
const FILE_TOOLS = new Set(["read", "write", "edit"]);
const STATE_CLASS = { running: "run", failed: "err", cancelled: "cancelled", done: "" };
const baseName = path => path.split(/[\\/]/).filter(Boolean).pop() || path;

function fileIcon(path) {
  const name = baseName(path).toLowerCase();
  const suffixes = [name, ...[...name.matchAll(/\./g)].map(m => name.slice(m.index + 1)).filter(Boolean)];
  const id = FILE_ICONS.names[name] || suffixes.map(s => FILE_ICONS.exts[s]).find(Boolean) || "DOCUMENT";
  const [view, body] = FILE_ICONS.svgs[id];
  const wrap = document.createElement("span");
  wrap.innerHTML = `<svg class="fi" viewBox="0 0 ${view} ${view}" aria-hidden="true">${body}</svg>`;
  return wrap.firstChild;
}

const fileBadge = path => h("span", { class: "badge" }, h("span", { class: "well" }, fileIcon(path)), h("span", { class: "name" }, baseName(path)));

const plural = (n, one, many) => `${n} ${n === 1 ? one : many}`;
function toolSummary(tools) {
  const scripts = tools.filter(t => t.name === "codemode").length;
  tools = tools.flatMap(t => t.calls?.length ? t.calls : t.name === "codemode" ? [] : [t]);
  if (!tools.length && scripts) return `Ran ${plural(scripts, "script", "scripts")}`;
  let commands = 0, reads = 0, searches = 0, fetches = 0, todos = 0, other = 0, failed = 0, cancelled = 0;
  const edited = new Set();
  for (const t of tools) {
    if (t.state === "cancelled") { cancelled++; continue; }
    if (t.state === "failed") failed++;
    if (t.name === "bash") commands++;
    else if (t.name === "write" || t.name === "edit") edited.add(t.subject || t.id);
    else if (t.name === "read") reads++;
    else if (t.name === "grep" || t.name === "find" || t.name === "ls") searches++;
    else if (/fetch/.test(t.name)) fetches++;
    else if (/todo/.test(t.name)) todos++;
    else other++;
  }
  const parts = [];
  if (commands) parts.push(`ran ${plural(commands, "command", "commands")}`);
  if (edited.size) parts.push(`edited ${plural(edited.size, "file", "files")}`);
  if (reads) parts.push(`read ${plural(reads, "file", "files")}`);
  if (searches) parts.push(`searched ${plural(searches, "time", "times")}`);
  if (fetches) parts.push(`fetched ${plural(fetches, "page", "pages")}`);
  if (todos) parts.push("updated todos");
  if (other) parts.push(`called ${plural(other, "tool", "tools")}`);
  if (failed) parts.push(`${failed} failed`);
  if (cancelled) parts.push(`${cancelled} cancelled`);
  const s = parts.join(" · ");
  return s.charAt(0).toUpperCase() + s.slice(1);
}

function toolGroup(tools, open, onToggle, isOpen, toggleCall) {
  const live = tools.some(t => t.state === "running");
  const block = h("div", { class: `tools${open ? " open" : ""}` });
  const head = h("button", { onclick: () => { block.classList.toggle("open"); onToggle(block.classList.contains("open")); haptic(4); } },
    icon("chevDown", "chev"), h("span", { class: `sum${live ? " shimmer" : ""}` }, toolSummary(tools)));
  const toolRow = t => {
    const [verb, iconName] = TOOL_VIEW[t.name] || ["Tool", "tool"];
    const arg = TOOL_VIEW[t.name] ? t.subject || "" : [t.name, t.subject].filter(Boolean).join(" · ");
    const subject = FILE_TOOLS.has(t.name) && t.subject ? fileBadge(t.subject) : h("span", { class: "arg" }, arg.replace(/\s+/g, " "));
    return h("div", { class: `item ${STATE_CLASS[t.state] || ""}`, "aria-label": `${verb} ${arg} · ${t.state}` },
      h("span", { class: "lead" }, t.state === "running" ? glyph("trail") : icon(iconName)),
      h("span", { class: "verb" }, verb), subject);
  };
  const items = tools.map(t => {
    if (t.name !== "codemode" && !t.calls?.length) return toolRow(t);
    const key = `${t.id}#calls`;
    const nested = h("div", { class: `nested${isOpen(key, true) ? " open" : ""}` });
    const label = t.name === "codemode" ? "Codemode" : t.name;
    const head = h("button", { class: `item ${STATE_CLASS[t.state] || ""}`, onclick: () => {
      nested.classList.toggle("open");
      toggleCall(key, nested.classList.contains("open"));
      haptic(4);
    } }, h("span", { class: "lead" }, t.state === "running" ? glyph("trail") : icon("tool")),
    h("span", { class: "verb" }, label), icon("chevDown", "chev"));
    const children = (t.calls || []).flatMap(call => [
      toolRow(call),
      call.error || call.state === "cancelled" ? h("div", { class: `call-note ${STATE_CLASS[call.state] || ""}` }, call.error || "Cancelled or unfinished") : null,
    ]);
    nested.append(head, h("div", { class: "children" }, children));
    return nested;
  });
  block.append(head, h("div", { class: "rail" }, items));
  return block;
}

function workedFor(ms) {
  const secs = Math.floor(ms / 1000);
  if (secs < 60) return `${secs}s`;
  if (secs < 3600) return `${Math.floor(secs / 60)}m ${secs % 60}s`;
  return `${Math.floor(secs / 3600)}h ${Math.floor(secs / 60) % 60}m`;
}

function workedFold(ms, blocks, open, onToggle, changes) {
  const fold = h("div", { class: `worked${open ? " open" : ""}` });
  const head = h("button", { onclick: () => { fold.classList.toggle("open"); onToggle(fold.classList.contains("open")); haptic(4); } },
    h("span", {}, ms > 0 ? `Worked for ${workedFor(ms)}` : "Worked"), icon("chevDown", "chev"));
  fold.append(h("div", { class: "work-head" }, head, changes), h("div", { class: "body" }, ...blocks));
  return fold;
}

// Providers often end an error with the response body as JSON; its message is the readable part.
function errorSummary(raw) {
  const at = raw.indexOf("{");
  let line = raw;
  if (at >= 0) {
    try {
      const body = JSON.parse(raw.slice(at));
      const message = [body?.error?.message, body?.message, body?.error].find(v => typeof v === "string");
      const status = raw.slice(0, at).trimEnd().replace(/:+$/, "");
      if (message) line = status ? `${status}: ${message}` : message;
    } catch {}
  }
  return line.split(/\s+/).filter(Boolean).join(" ");
}

// Most errors come from the model provider and can't be fixed here, so show one quiet line
// and keep the raw text behind a disclosure for reporting.
function errorBlock(raw, attempts, fate, hint) {
  const summary = errorSummary(raw);
  const label = fate === "ended" ? summary
    : fate === "retrying" ? `Retrying · ${summary}`
    : attempts > 1 ? `Retried ${attempts} times · ${summary}` : `Retried · ${summary}`;
  const note = [fate === "ended" && attempts > 1 && `Failed after ${attempts} attempts.`, hint && "Send a message to try again."]
    .filter(Boolean).join(" ");
  const expandable = summary !== raw || raw.length > 120;
  const head = h(expandable ? "summary" : "div", { class: "head" }, icon("alert"), h("span", { class: "sum" }, label),
    expandable ? icon("chevDown", "chev") : null);
  return h(expandable ? "details" : "div", { class: `err${fate === "ended" ? "" : " quiet"}` }, head,
    note ? h("div", { class: "note" }, note) : null,
    expandable ? h("div", { class: "raw" }, raw) : null);
}

const textOf = m => m.parts.filter(p => p.kind === "text").map(p => p.text).join("\n\n");
// A link to a file on the Mac, such as a pasted image, which the phone
// can't open: its label stays, and the image chips open the images.
const MAC_LINK = /\[([^\]]+)\]\((?:<\/[^>]*>|\/[^)\s]*)\)/g;

let handoff = null;

function chatView(machine, id, fromList) {
  const isDraft = !id;
  const draft = isDraft ? newDraft() : null;
  if (isDraft) machine = draft.machine;
  const cached = store.chats?.find(c => c.id === id && c.machine === machine);
  const titleEl = h("div", { class: "t" }, isDraft ? "New chat" : cached ? chatTitle(cached) : " ");
  const subEl = h("div", { class: "s" }, " ");
  const bar = h("div", { class: "bar floating" }, h("div", { class: "bar-card glass" },
    h("button", { class: "circle", "aria-label": "Back", onclick: () => { haptic(5); fromList ? history.back() : go("#/"); } }, icon("back")),
    h("div", { class: "grow" }, titleEl, subEl),
    !isDraft && h("a", { class: "circle", "aria-label": "Chat details", href: `${chatHash(machine, id)}/details` }, icon("info")),
    isDraft ? h("div", { class: "circle" }) : h("button", { class: "circle", "aria-label": "More", onclick: () => menu() }, icon("more"))));
  const older = h("button", { class: "older hide", onclick: () => loadEarlier() }, "Load earlier messages");
  const started = !isDraft && handoff?.chat === id ? handoff.text : null;
  if (started) handoff = null;
  const msgs = h("div", { class: `msgs${isDraft ? " blank" : ""}` }, older,
    isDraft ? h("div", { class: "hero" }, machine ? "What are we building?" : "No Mac is ready")
      : started ? null
      : [h("div", { class: "skeleton", style: { margin: "0", alignSelf: "flex-end", width: "60%" } }), h("div", { class: "skeleton", style: { margin: "0", height: "120px" } })]);
  const secs = h("span", { class: "secs" });
  const workLabel = h("span", { class: "shimmer" }, "Working");
  const working = h("div", { class: "working hide" }, glyph("trail"), workLabel, secs);
  const questionSlot = h("div");
  msgs.append(working, questionSlot);
  const scroll = h("div", { class: "scroll" }, msgs);
  const textarea = h("textarea", { rows: 1, "aria-label": "Message", spellcheck: "true", placeholder: isDraft ? "Describe the task" : "Message" });
  const sendBtn = h("button", { class: "send", "aria-label": "Send", disabled: true }, icon("send"));
  const Speech = window.SpeechRecognition || window.webkitSpeechRecognition;
  const micBtn = Speech && h("button", { class: "mic", "aria-label": "Dictate", onclick: () => dictate() }, icon("mic"));
  let dictation = null, polishing = false;
  const recTime = h("span", { class: "rec-time" }, "0:00");
  const recorder = Speech && h("div", { class: "recorder", "aria-live": "polite" },
    h("div", { class: "wave", "aria-label": "Listening" }, Array.from({ length: 72 }, (_, i) =>
      h("i", { style: { "--h": (0.3 + ((i * 37) % 70) / 100).toFixed(2), "--d": `${380 + ((i * 53) % 320)}ms`, "--o": `-${(i * 97) % 600}ms` } }))),
    recTime,
    h("span", { class: "rec-busy" }, glyph("spin"), "Cleaning up…"));
  const jump = h("button", { class: "jump glass", "aria-label": "Scroll to bottom", onclick: () => toBottom(true) }, icon("back"));
  const modelChip = h("button", { class: "model-chip", "aria-label": "Model", onclick: () => modelSheet() });
  const meta = h("div", { class: "composer-meta" });
  const ctxSlot = h("div", { class: "ctx-slot" });
  const footer = h("div", { class: "composer-foot hide" }, meta, ctxSlot);
  const skillMenu = h("div", { class: "skill-menu glass hide", role: "listbox" });
  let attached = [];
  const attachments = h("div", { class: "attachments hide" });
  const picker = h("input", { type: "file", accept: "image/*", multiple: true, hidden: true });
  picker.addEventListener("change", () => attach([...picker.files]));
  const attachBtn = h("button", { class: "attach", "aria-label": "Add images", onclick: () => { picker.value = ""; picker.click(); } }, icon("plus"));
  const composerBox = h("div", { class: "composer glass" }, attachments, textarea, recorder, picker,
    h("div", { class: "composer-tools" }, attachBtn, modelChip, h("span", { class: "spacer" }), micBtn, sendBtn));
  const queueRows = h("div", { class: "queue-rows" });
  const queueEditor = h("div", { class: "queue-editor hide" });
  const queuePanel = h("div", { class: "waiting glass hide" }, queueRows, queueEditor);
  let queueEdit = null;
  const dock = h("div", { class: "dock" }, jump, skillMenu, h("div", { class: "dock-base" },
    queuePanel, composerBox,
    footer));
  const offline = offlineBanner();
  const macOffline = h("div", { class: "offline glass hide" });
  const elsewhere = h("div", { class: "offline glass hide" }, icon("alert"), "Open in a terminal",
    h("button", { class: "open", onclick: () => takeOver() }, "Take over"));
  const el = h("div", { class: "view" }, scroll, bar, offline.el, macOffline, elsewhere, dock);
  const dockSize = new ResizeObserver(() => el.style.setProperty("--dock", `${dock.offsetHeight}px`));
  dockSize.observe(dock);

  let chat = null, read = null, frame = null, ids = [], keepAnchor = false, pending = [];
  const feedMessages = new Map();
  let before = [], beforeChanges = [];
  let info = null, infoFor = "", infoAt = 0;
  const rendered = new Map();
  const openGroups = new Map();
  let expandTools = false;
  if (machine) {
    call(machine, "get_settings").then(s => {
      if (gone || !!s.expandTools === expandTools) return;
      expandTools = !!s.expandTools;
      if (read) drawMessages();
    }, () => {});
  }
  let questionId = null;
  const api = (tool, args = {}) => call(machine, tool, { chat: id, ...args });
  const draftKey = id || "new";
  if (started) {
    const bubble = userBubble({ parts: [{ kind: "text", text: started }] }, true);
    pending.push({ text: started, el: bubble });
    msgs.insertBefore(bubble, working);
  }

  const nearBottom = () => scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight < 120;
  const toBottom = smooth => scroll.scrollTo({ top: scroll.scrollHeight, behavior: smooth ? "smooth" : "auto" });
  scroll.addEventListener("scroll", () => jump.classList.toggle("on", !nearBottom()), { passive: true });

  const isWorking = () => ["working", "awaitingInput"].includes(statusOf(chat));
  // The first message is creating the chat; typing must not re-enable Send meanwhile.
  let creating = false;
  function updateComposer() {
    const text = textarea.value.trim() || attached.length;
    const stop = !text && isWorking();
    sendBtn.classList.toggle("stop", stop);
    sendBtn.replaceChildren(icon(stop ? "stop" : "send"));
    sendBtn.disabled = Boolean(dictation) || polishing || (isDraft ? creating || !text || !machine : !text && !stop);
    sendBtn.setAttribute("aria-label", stop ? "Stop" : "Send");
    textarea.disabled = attachBtn.disabled = isDraft && creating;
    if (micBtn) micBtn.disabled = polishing || (isDraft && creating);
  }
  textarea.addEventListener("input", () => {
    textarea.style.height = "auto";
    textarea.style.height = `${Math.min(textarea.scrollHeight, window.innerHeight * 0.4)}px`;
    updateComposer();
    drafts[draftKey] = textarea.value;
    if (skillsError) skillsFor = "";
    drawSkills();
  });
  textarea.addEventListener("keydown", e => {
    const first = !skillMenu.classList.contains("hide") && skillMenu.querySelector(".skill");
    if (first && (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey))) { e.preventDefault(); first.click(); return; }
    if (e.key === "Escape" && !skillMenu.classList.contains("hide")) { e.preventDefault(); skillMenu.classList.add("hide"); return; }
    // Enter sends on a hardware keyboard; phones keep Enter for new lines.
    if (e.key === "Enter" && !e.shiftKey && !matchMedia("(pointer: coarse)").matches) { e.preventDefault(); sendBtn.click(); }
  });
  for (const type of ["click", "keyup"]) textarea.addEventListener(type, e => e.key !== "Escape" && drawSkills());
  // Late, so a tap that blurs the text still lands on its skill.
  textarea.addEventListener("blur", () => setTimeout(() => document.activeElement !== textarea && skillMenu.classList.add("hide"), 200));

  const composerTarget = () => isDraft ? (draft.project ? { project: draft.project } : {}) : { chat: id };
  let skills = null, skillsError = "", skillsFor = "";
  function loadSkills() {
    const key = isDraft ? `${machine}/${draft.project}` : id;
    if (key === skillsFor) return;
    skillsFor = key;
    skills = null;
    skillsError = "";
    if (isDraft && !machine) { skills = []; return; }
    call(machine, "list_skills", composerTarget()).then(r => {
      if (key === skillsFor) skills = r.skills || [];
    }, e => {
      if (key === skillsFor) { skills = []; skillsError = e.message; }
    }).then(() => key === skillsFor && drawSkills());
  }

  function skillQuery() {
    const pos = textarea.selectionStart;
    if (pos !== textarea.selectionEnd) return null;
    const m = /(?:^|\s)\$([\w:-]*)$/.exec(textarea.value.slice(0, pos));
    return m && { start: pos - m[1].length - 1, end: pos, text: m[1].toLowerCase() };
  }

  function drawSkills() {
    const query = document.activeElement === textarea && skillQuery();
    if (!query) { skillMenu.classList.add("hide"); return; }
    loadSkills();
    const found = (skills || []).filter(s => s.name.toLowerCase().includes(query.text))
      .sort((a, b) => b.name.toLowerCase().startsWith(query.text) - a.name.toLowerCase().startsWith(query.text));
    if (skills?.length && query.text && !found.length) { skillMenu.classList.add("hide"); return; }
    const note = text => h("div", { class: "skill-note" }, text);
    skillMenu.replaceChildren(...(!skills ? [note("Loading skills…")]
      : skillsError ? [note(`Couldn't load the skills: ${skillsError}`)]
      : !found.length ? [note(skills.length ? "No matching skills" : "No skills available")]
      : found.map(s => h("button", { class: "skill", role: "option",
        // Keep the keyboard up: the tap mustn't take focus from the text.
        onpointerdown: e => e.preventDefault(), onmousedown: e => e.preventDefault(),
        onclick: () => pickSkill(s) }, icon("skill"), h("span", { class: "name" }, s.name), h("span", { class: "desc" }, s.description || "")))));
    skillMenu.classList.remove("hide");
    skillMenu.scrollTop = 0;
  }

  function pickSkill(skill) {
    const query = skillQuery();
    if (!query) return;
    haptic(5);
    const value = textarea.value;
    const after = value.slice(query.end);
    const insert = `$${skill.name}${/^\s/.test(after) ? "" : " "}`;
    textarea.value = value.slice(0, query.start) + insert + after;
    const caret = query.start + insert.length + (/^\s/.test(after) ? 1 : 0);
    textarea.setSelectionRange(caret, caret);
    textarea.focus();
    textarea.dispatchEvent(new Event("input"));
  }

  function withSkillRefs(text) {
    const refs = new Map((skills || []).map(s => [s.name, s.ref]));
    return refs.size ? text.replace(/(^|\s)\$([\w-]+(?::[\w-]+)*)/g, (all, lead, name) => (refs.has(name) ? lead + refs.get(name) : all)) : text;
  }
  function dictate() {
    if (dictation) { dictation.stop(); return; }
    haptic(5);
    const typed = textarea.value;
    const lead = typed && !/\s$/.test(typed) ? " " : "";
    let earlier = "", heard = "", failed = false, rec = null;
    const session = {
      stopped: false, cancelled: false,
      stop() { this.stopped = true; rec.stop(); },
      abort() { this.stopped = this.cancelled = true; rec.abort(); },
    };
    if (!listen()) return;
    dictation = session;
    micBtn.classList.add("on");
    const started = Date.now();
    const tick = () => {
      const s = Math.floor((Date.now() - started) / 1000);
      recTime.textContent = `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
    };
    tick();
    const clock = setInterval(tick, 500);
    showRecorder("recording");

    function listen() {
      rec = new Speech();
      rec.lang = navigator.language;
      rec.continuous = true;
      rec.interimResults = true;
      rec.onresult = onresult;
      rec.onerror = e => {
        if (e.error === "aborted" || e.error === "no-speech") return;
        failed = true;
        toast({ title: "Dictation stopped", body: e.error === "not-allowed" ? "Microphone access is off for this app." : e.message || e.error, kind: "error" });
      };
      rec.onend = () => {
        earlier = [earlier, heard].filter(Boolean).join(" ");
        heard = "";
        // Android Chrome ends recognition at each pause even in continuous mode.
        if (!session.stopped && !failed && listen()) return;
        if (dictation === session) dictation = null;
        clearInterval(clock);
        micBtn.classList.remove("on");
        if (!session.cancelled && earlier.trim()) polish(typed + lead, earlier);
        else showRecorder("");
      };
      try { rec.start(); return true; } catch (e) { toast({ title: "Couldn't start dictation", body: e.message, kind: "error" }); return false; }
    }
    function onresult(e) {
    // Android Chrome appends phrase updates as new results; replace continuations instead of repeating them.
      const phrases = [];
      for (const r of e.results) {
        const said = r[0].transcript.trim();
        if (!said) continue;
        const last = phrases.length - 1;
        if (last >= 0 && words(said).startsWith(words(phrases[last]))) phrases[last] = said;
        else phrases.push(said);
      }
      heard = phrases.join(" ");
    }
  }
  function showRecorder(state) {
    composerBox.classList.toggle("recording", state === "recording");
    composerBox.classList.toggle("polishing", state === "polishing");
    updateComposer();
  }
  const stopDictation = () => dictation?.abort();

  async function polish(before, heard) {
    polishing = true;
    micBtn.disabled = true;
    showRecorder("polishing");
    let text = heard;
    let timer;
    try {
      const timeout = new Promise((_, reject) => {
        timer = setTimeout(() => reject(new Error("The Mac didn't answer in time.")), POLISH_TIMEOUT);
      });
      ({ text } = await Promise.race([call(machine, "polish_dictation", { ...composerTarget(), text: heard }), timeout]));
    } catch (e) {
      if (!gone) toast({ title: "Couldn't clean up dictation", body: `${e.message} The words are as heard.`, kind: "error" });
    } finally {
      clearTimeout(timer);
    }
    if (gone) return;
    polishing = false;
    micBtn.disabled = false;
    textarea.value = before + text;
    // Visible first: a hidden textarea measures no height to grow to.
    showRecorder("");
    textarea.dispatchEvent(new Event("input"));
  }
  const words = s => s.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, " ").trim();

  textarea.value = drafts[draftKey] || "";
  sendBtn.addEventListener("click", () => (sendBtn.classList.contains("stop") ? stop() : send()));

  async function attach(files) {
    const room = MAX_IMAGES - attached.length;
    if (files.length > room) toast({ title: `A message takes up to ${MAX_IMAGES} images`, kind: "input", timeout: 2400 });
    for (const file of files.slice(0, Math.max(0, room))) {
      try { attached.push(await imageFor(file)); }
      catch (e) { toast({ title: "Couldn't add the image", body: e.message, kind: "error" }); }
      drawAttachments();
    }
  }

  function drawAttachments() {
    attachments.classList.toggle("hide", !attached.length);
    attachments.replaceChildren(...attached.map(image => h("div", { class: "thumb" },
      h("img", { src: image.url, alt: "" }),
      h("button", { "aria-label": "Remove", onclick: () => { attached = attached.filter(a => a !== image); URL.revokeObjectURL(image.url); drawAttachments(); } }, icon("close")))));
    updateComposer();
  }

  function takeImages() {
    const taken = attached;
    attached = [];
    drawAttachments();
    return {
      images: taken.map(({ mimeType, data }) => ({ mimeType, data, file: { id: crypto.randomUUID() } })),
      parts: taken.map((_, index) => ({ kind: "image", index })),
      restore: () => { if (!attached.length) { attached = taken; drawAttachments(); } },
      done: () => taken.forEach(image => URL.revokeObjectURL(image.url)),
    };
  }

  async function send() {
    stopDictation();
    if (isDraft) return create();
    const typed = textarea.value.trim();
    if (!typed && !attached.length) return;
    const text = withSkillRefs(typed);
    haptic(10);
    textarea.value = "";
    delete drafts[id];
    textarea.style.height = "auto";
    const images = takeImages();
    drawSkills();
    const bubble = userBubble({ parts: [...(text ? [{ kind: "text", text }] : []), ...images.parts] }, true);
    pending.push({ text, el: bubble });
    msgs.insertBefore(bubble, working);
    toBottom(true);
    try {
      const sent = await api("send_message", images.images.length ? { text, images: images.images } : { text });
      for (const item of pending) if (item.el === bubble) item.text = sent.text;
      if (sent.delivery === "queued" || sent.delivery === "handled") {
        bubble.remove();
        pending = pending.filter(p => p.el !== bubble);
      }
      images.done();
      feed.now();
    } catch (e) {
      bubble.remove();
      pending = pending.filter(p => p.el !== bubble);
      // Don't overwrite what was typed while it was sending.
      if (!textarea.value.trim()) {
        textarea.value = typed;
        updateComposer();
      }
      images.restore();
      toast({ title: "Not sent", body: e.message, kind: "error" });
    }
  }

  async function takeOver() {
    if (!confirm("Take over this chat? Quit pi in the terminal first, or both will write to it.")) return;
    haptic(10);
    try {
      await api("take_over_chat", {});
      elsewhere.classList.add("hide");
      feed.now();
    } catch (e) {
      toast({ title: "Not taken over", body: e.message, kind: "error" });
    }
  }

  async function stop() {
    haptic([10, 30, 10]);
    sendBtn.disabled = true;
    try {
      await api("interrupt_chat");
      feed.now();
    } catch (e) { toast({ title: "Couldn't stop", body: e.message, kind: "error" }); }
    finally { updateComposer(); }
  }

  function menu() {
    haptic(5);
    sheet(close => [
      h("h2", {}, chat ? chatTitle(chat) : "Chat"),
      chat && h("div", { class: "note", style: { marginTop: "-8px" } },
        [shortModel(chat.model), chat.reasoning, chat.project?.name, chat.branch, severalMacs() && machineName(machine)].filter(Boolean).join(" · ")),
      h("div", { class: "group" },
        isWorking() && itemRow({ iconName: "stop", label: "Stop the agent", cls: "danger", onclick: () => { close(); stop(); } }),
        itemRow({ iconName: "edit", label: "Rename", onclick: renameSheet }),
        chat && itemRow({ iconName: "copy", label: "Copy Chat ID", onclick: () => { close(); copyText(chat.id); toast({ title: "Chat ID copied", kind: "done", timeout: 1800 }); } }),
        itemRow({ iconName: "trash", label: "Delete", cls: "danger", onclick: deleteSheet })),
    ]);
  }

  function deleteSheet() {
    haptic(5);
    sheet(close => {
      const remove = h("button", { class: "btn danger full", style: { marginTop: "12px" }, onclick: async () => {
        remove.disabled = true;
        try {
          await api("delete_chat");
          const toList = () => location.replace("#/");
          if (history.state?.sheet) addEventListener("popstate", toList, { once: true });
          else toList();
          close();
        } catch (e) { toast({ title: "Couldn't delete", body: e.message, kind: "error" }); remove.disabled = false; }
      } }, "Delete");
      const title = chat ? chatTitle(chat).replace(/\s+/g, " ").trim() : "";
      const what = title ? `“${title.length > 80 ? `${title.slice(0, 80).trimEnd()}…` : title}”` : "This chat";
      return [
        h("h2", {}, "Delete this chat?"),
        h("div", { class: "note" }, `${what} and its pi session are deleted for good. If its agent is working, it stops.`),
        remove,
      ];
    });
  }

  function renameSheet() {
    haptic(5);
    sheet(close => {
      const field = h("input", { class: "field", maxlength: 200, enterkeyhint: "done" });
      field.value = chat ? chatTitle(chat) : "";
      const save = h("button", { class: "btn solid full", style: { marginTop: "12px" }, onclick: async () => {
        const title = field.value.trim();
        if (!title) return;
        save.disabled = true;
        try {
          await api("rename_chat", { title });
          close();
          feed.now();
        } catch (e) { toast({ title: "Couldn't rename", body: e.message, kind: "error" }); save.disabled = false; }
      } }, "Save");
      field.addEventListener("keydown", e => e.key === "Enter" && save.click());
      setTimeout(() => field.focus(), 250);
      return [h("h2", {}, "Rename"), field, save];
    });
  }

  function openImage(m, index) {
    haptic(4);
    const head = h("h2", {}, `Image ${index + 1}`);
    sheet((close, fill) => {
      api("chat_image", { message: m.id, index }).then(img => fill([head, h("img", { class: "shot", src: `data:${img.mimeType};base64,${img.data}` })]),
        e => fill([head, h("div", { class: "note" }, e.message)]));
      return [head, h("div", { class: "note" }, "Loading…")];
    });
  }

  function grouped(parts) {
    const out = [];
    parts.forEach((p, at) => {
      if (p.kind === "thinking") return;
      const last = out[out.length - 1];
      if (p.kind === "tool" && last?.kind === "tools") last.tools.push(p);
      else out.push(p.kind === "tool" ? { kind: "tools", tools: [p], at } : p);
    });
    return out;
  }

  const isOpen = (key, byDefault) => openGroups.get(key) ?? byDefault;

  function toolsBlock(m, g, byDefault = false) {
    const key = `${m.id}#${g.at}`;
    return toolGroup(g.tools, isOpen(key, byDefault), on => openGroups.set(key, on), isOpen, (key, on) => openGroups.set(key, on));
  }


  function userBubble(m, isPending = false) {
    const images = m.parts.filter(p => p.kind === "image");
    const tools = grouped(m.parts).filter(p => p.kind === "tools");
    const text = textOf(m);
    return h("div", { class: `msg user${isPending ? " pending new" : ""}` },
      ...tools.map(g => toolsBlock(m, g)),
      text || images.length ? h("div", { class: "bubble" },
        text ? markdownBody(text.replace(MAC_LINK, "$1")) : null,
        images.length ? h("div", { class: "shots" }, images.map(p => h("button", { class: "chip", onclick: () => !isPending && openImage(m, p.index) }, icon("image"), `Image ${p.index + 1}`))) : null) : null);
  }

  function assistantMessage(m, isLast, startedAt, changes) {
    const streaming = m.status === "streaming" || (isLast && isWorking());
    const parts = grouped(m.parts);
    const blocks = parts.map((p, i) => {
      if (p.kind === "error") {
        const fate = i < parts.length - 1 ? "recovered" : streaming ? "retrying" : "ended";
        return errorBlock(p.error, p.attempts, fate, fate === "ended" && isLast);
      }
      if (p.kind === "note") return h("div", { class: "turn-note" }, p.text);
      if (p.kind === "tools") return toolsBlock(m, p, streaming && expandTools && i === parts.length - 1);
      const body = markdownBody(p.text);
      if (streaming && i === parts.length - 1) {
        const lastBlock = body.lastElementChild;
        (lastBlock && !lastBlock.classList.contains("code") ? lastBlock : body).append(h("span", { class: "caret" }));
      }
      return body;
    });
    const answer = parts.findLastIndex(p => p.kind === "text");
    if (!streaming && answer > 0) {
      const key = `${m.id}#worked`;
      const fold = workedFold(startedAt ? m.endedAt - startedAt : 0, blocks.slice(0, answer),
        isOpen(key, false), on => openGroups.set(key, on), changes && changesButton(changes));
      blocks.splice(0, answer, fold, h("div", { class: "worked-rule" }));
    } else if (!streaming && changes) {
      blocks.unshift(h("div", { class: "work-head" }, changesButton(changes)));
    }
    return h("div", { class: "msg assistant" }, ...blocks,
      m.status === "aborted" ? h("div", { class: "aborted" }, "Stopped") : null);
  }

  function drawMessages() {
    const stick = nearBottom() || !rendered.size;
    const anchor = keepAnchor ? scroll.scrollHeight - scroll.scrollTop : null;
    const firstPaint = !rendered.size;
    const nodes = [];
    const last = read.messages[read.messages.length - 1];
    let startedAt = null;
    for (const m of read.messages) {
      if (m.role === "system") continue;
      if (m.role === "user") startedAt = m.createdAt;
      const isLast = m === last;
      const changes = m.role === "assistant" && (!isLast || (!isWorking() && !read.pendingInput))
        ? read.turnChanges.find(t => t.after === m.id) : null;
      const sig = JSON.stringify([m.parts, m.status, isLast && isWorking(), expandTools, startedAt, m.endedAt, changes]);
      let entry = rendered.get(m.id);
      if (!entry || entry.sig !== sig) {
        const node = m.role === "user" ? userBubble(m) : assistantMessage(m, isLast, startedAt, changes);
        if (!entry && !firstPaint) node.classList.add("new");
        entry = { sig, node };
        rendered.set(m.id, entry);
      }
      nodes.push(entry.node);
    }
    pending = pending.filter(p => {
      const landed = read.messages.some(m => m.role === "user" && textOf(m).trim() === p.text);
      if (landed) p.el.remove();
      return !landed;
    });
    const queue = [...(read.run?.steering || []), ...(read.run?.followUp || [])];
    for (const p of pending) p.el.classList.toggle("queued", queue.includes(p.text));
    const others = queue.filter(text => !pending.some(p => p.text === text)).map(queuedBubble);
    for (const text of queuedBubbles.keys()) if (!queue.includes(text)) queuedBubbles.delete(text);
    const failure = read.failure && !read.messages.some(m => m.parts.some(p => p.kind === "error" && p.error === read.failure))
      ? errorBlock(read.failure, 1, "ended", false) : null;
    reconcile(msgs, [older, ...nodes, ...(failure ? [failure] : []), ...pending.map(p => p.el), ...others, working, questionSlot]);
    older.classList.toggle("hide", !read.olderRemaining);
    drawWorking();
    drawQuestion(read.pendingInput);
    drawQueue();
    if (anchor != null) { scroll.scrollTop = scroll.scrollHeight - anchor; keepAnchor = false; }
    else if (stick) toBottom(!firstPaint);
  }

  function drawQueue() {
    const queued = read?.queued || [];
    queuePanel.classList.toggle("hide", !queued.length && !queueEdit);
    const header = h("div", { class: "queue-head" }, h("strong", {}, `Queued · ${queued.length}`));
    if (queued.length && !isWorking()) header.append(h("button", { class: "btn", onclick: async () => {
      try { await api("resume_queue"); feed.now(); }
      catch (e) { toast({ title: "Couldn't send the queued message", body: e.message, kind: "error" }); }
    } }, "Send next"));
    queueRows.replaceChildren(header, ...queued.map(message => h("div", { class: "queue-row" },
      h("span", { class: "queue-text" }, message.text || "Image message",
        message.images ? ` · ${message.images} image(s)` : "",
        message.error && h("small", { class: "queue-error" }, message.error)),
      h("button", { "aria-label": "Edit queued message", onclick: () => editQueue(message) }, icon("edit")),
      h("button", { "aria-label": "Delete queued message", onclick: async () => {
        try {
          await api("delete_queued_message", { id: message.id });
          if (queueEdit?.id === message.id) closeQueueEditor();
          feed.now();
        } catch (e) { toast({ title: "Couldn't remove the queued message", body: e.message, kind: "error" }); }
      } }, icon("trash")),
      h("button", { "aria-label": "Send queued message now", onclick: async () => {
        try {
          await api("steer_queued_message", { id: message.id });
          if (queueEdit?.id === message.id) closeQueueEditor();
          feed.now();
        } catch (e) { toast({ title: "Couldn't steer the queued message", body: e.message, kind: "error" }); }
      } }, icon("send")))));
  }

  function closeQueueEditor() {
    queueEdit = null;
    queueEditor.classList.add("hide");
    queueEditor.replaceChildren();
  }

  function editQueue(message) {
    const field = h("textarea", { rows: 3, "aria-label": "Edit queued message", spellcheck: "true" });
    field.value = message.text;
    queueEdit = { id: message.id, field };
    const cancel = h("button", { class: "btn", onclick: () => { closeQueueEditor(); drawQueue(); } }, "Cancel");
    const save = h("button", { class: "btn primary", onclick: async () => {
      save.disabled = cancel.disabled = true;
      try {
        await api("edit_queued_message", { id: message.id, text: withSkillRefs(field.value.trim()) });
        if (queueEdit?.field === field) closeQueueEditor();
        feed.now();
      } catch (e) { toast({ title: "Couldn't edit the queued message", body: e.message, kind: "error" }); }
      finally { save.disabled = cancel.disabled = false; }
    } }, "Save");
    queueEditor.classList.remove("hide");
    queueEditor.replaceChildren(field, h("div", { class: "queue-actions" }, cancel, save));
    field.focus();
  }

  const queuedBubbles = new Map();
  function queuedBubble(text) {
    if (!queuedBubbles.has(text)) {
      const el = userBubble({ parts: [{ kind: "text", text }] }, true);
      el.classList.add("queued");
      queuedBubbles.set(text, el);
    }
    return queuedBubbles.get(text);
  }

  function drawWorking() {
    const last = read?.messages[read.messages.length - 1];
    const quiet = !last || last.role === "user"
      || !last.parts.some(p => p.kind === "text" || (p.kind === "tool" && p.state === "running"));
    const { retry, compacting } = read?.run || {};
    working.classList.toggle("hide", !(isWorking() && (quiet || retry || compacting)));
    if (retry) {
      const left = retry.at ? Math.max(0, Math.round((Date.parse(retry.at) - Date.now()) / 1000)) : 0;
      workLabel.textContent = `Retry ${retry.attempt} of ${retry.maxAttempts}${left ? ` in ${left}s` : ""}`;
      working.title = retry.error || "";
      secs.textContent = "";
      return;
    }
    workLabel.textContent = compacting ? "Compacting context" : "Working";
    working.title = "";
    const lastUser = [...(read?.messages || [])].reverse().find(m => m.role === "user");
    const since = lastUser?.createdAt;
    secs.textContent = since ? `${Math.max(0, Math.round((Date.now() - since) / 1000))}s` : "";
  }
  let gone = false, modelsPromise = null, redrawModels = null;
  const clock = setInterval(() => {
    if (read && isWorking()) drawWorking();
    if (!document.hidden) refreshModels();
  }, 1000);

  function refreshModels(force = false) {
    if (!machine) return;
    const entry = catalog(machine, force);
    if (modelsPromise === entry.promise) return;
    modelsPromise = entry.promise;
    const from = machine, previousDefault = entry.default;
    entry.promise.then(models => {
      if (gone || from !== machine) return;
      const previousModel = draft?.model;
      if (isDraft) fitDraft(models);
      if (isDraft && (previousModel !== draft.model || previousDefault !== entry.default)) loadInfo();
      drawInfo();
      redrawModels?.();
    }, error => { if (!gone) console.warn("list_models", error); });
  }

  const changeButtons = new Map();
  function changesButton(c) {
    const sig = `${c.files}|${c.additions}|${c.deletions}`;
    let kept = changeButtons.get(c.turn);
    if (!kept || kept.sig !== sig) {
      kept = { sig, node: h("a", { class: "turn-changes", href: `${chatHash(machine, id)}/changes/${encodeURIComponent(c.turn)}` },
        icon("diff"), h("span", {}, plural(c.files, "file", "files")),
        h("span", { class: "plus" }, `+${c.additions}`), h("span", { class: "minus" }, `−${c.deletions}`), icon("chevRight", "chev")) };
      changeButtons.set(c.turn, kept);
    }
    return kept.node;
  }

  function drawQuestion(input) {
    if (!input) { questionSlot.replaceChildren(); questionId = null; return; }
    if (questionId === input.id) return;
    questionId = input.id;
    haptic([12, 40, 12]);
    const buttons = [];
    const answer = async reply => {
      buttons.forEach(b => (b.disabled = true));
      haptic(10);
      try {
        await api("respond_to_input", { id: input.id, ...reply });
        feed.now();
      } catch (e) { toast({ title: "Not sent", body: e.message, kind: "error" }); buttons.forEach(b => (b.disabled = false)); }
    };
    const choice = (label, reply) => {
      const btn = h("button", { class: "opt", onclick: () => answer(reply) }, h("span", {}, label));
      buttons.push(btn);
      return btn;
    };
    let body;
    if (input.dialog === "select") body = h("div", { class: "opts" }, input.options.map(o => choice(o, { value: o })));
    else if (input.dialog === "confirm") body = h("div", { class: "opts" }, choice("Yes", { confirmed: true }), choice("No", { confirmed: false }));
    else {
      const field = h("textarea", { class: "field", rows: input.dialog === "editor" ? 3 : 1, placeholder: "Your answer" });
      field.value = input.prefill || "";
      const submit = h("button", { class: "btn solid full", style: { marginTop: "12px" }, onclick: () => answer({ value: field.value }) }, "Submit");
      buttons.push(submit);
      body = [field, submit];
    }
    questionSlot.replaceChildren(h("div", { class: "question" },
      h("div", { class: "head" }, glyph("dot", "var(--tone-input)"), "Needs your answer"),
      h("div", { class: "q" }, input.message ? `${input.title}: ${input.message}` : input.title), body));
    toBottom(true);
  }

  async function loadInfo() {
    infoAt = Date.now();
    try {
      if (!isDraft) info = await api("composer_info");
      else {
        const [from, project] = [machine, draft.project];
        const got = await call(from, "composer_info", project ? { project } : {});
        // The new chat's Mac or project may have changed while this loaded.
        if (from !== machine || project !== draft.project) return;
        info = got;
      }
      drawInfo();
    } catch (e) { console.warn("composer_info", e); }
  }

  const config = () => (isDraft ? draft
    : { model: info ? info.model : chat?.model, reasoning: info ? info.reasoning : chat?.reasoning });

  function drawInfo() {
    const { model, reasoning } = config();
    const entry = machine && catalog(machine);
    if (entry && !entry.ready) entry.promise.then(drawInfo, () => {});
    const label = entry?.ready?.find(m => m.id === model)?.label || shortModel(model) || "Default";
    const levels = entry?.ready ? levelsOf(entry.ready, model) : null;
    const showReasoning = reasoning && (!levels || levels.length > 1);
    modelChip.disabled = !machine;
    modelChip.replaceChildren(
      modelMark(model),
      h("span", { class: "name" }, label),
      // replaceChildren, unlike h(), prints null as "null": no level, no node.
      showReasoning ? h("span", { class: "lvl" }, reasoningName(reasoning)) : "",
      icon("chevDown", "chev"),
    );
    const project = isDraft && draft.projects.find(p => p.id === draft.project);
    const projectChip = isDraft && machine && h("button", { class: "project-chip", "aria-label": "Project", onclick: () => projectSheet() },
      tile(project || null), h("span", { class: "txt" }, project?.name || "No project"));
    if (!info) {
      meta.replaceChildren(projectChip || "");
      ctxSlot.replaceChildren();
      footer.classList.toggle("hide", !projectChip);
      return;
    }
    const usage = info.contextUsage;
    const fraction = usage?.window > 0 && usage.tokens != null ? usage.tokens / usage.window : null;
    const tone = fraction >= 0.9 ? "var(--danger)" : fraction >= 0.75 ? "var(--warning)" : "var(--secondary)";
    const left = info.checkout && h("span", { class: "branch-ref" }, icon("branch"), h("span", { class: "txt" }, info.branch || "No ref"));
    const percent = fraction == null ? "—" : `${Math.round(fraction * 100)}%`;
    const right = usage?.window > 0 && h("span", { class: "ctx", style: { color: fraction == null ? "var(--tertiary)" : tone },
      role: "img", "aria-label": `${percent} of the context window used` },
      ring(fraction || 0, tone), percent);
    meta.replaceChildren(projectChip || "", left || "");
    ctxSlot.replaceChildren(right || "");
    footer.classList.toggle("hide", !projectChip && !left && !right);
  }

  function modelSheet() {
    if (!machine) return;
    haptic(5);
    popover(modelChip, "model-popover", close => {
      let step = null;
      const search = h("input", {
        type: "search",
        class: "model-search",
        placeholder: "Search models",
        "aria-label": "Search models",
        autocomplete: "off",
        spellcheck: "false",
      });
      const listSlot = h("div", { class: "model-list" });
      const pick = async (change, after) => {
        haptic(5);
        if (isDraft) {
          Object.assign(draft, change);
          const models = catalog(machine).ready;
          if (models) fitDraft(models);
          drawHeader();
          if (after) after();
          else draw();
          return;
        }
        try {
          const saved = await api("set_chat_model", change);
          info = { ...info, ...saved };
          prefs.set({ ...prefs.get(), machine, model: saved.model, reasoning: saved.reasoning });
          drawInfo();
          if (after) after();
          else draw();
        } catch (e) { toast({ title: "Couldn't change the model", body: e.message, kind: "error" }); }
      };
      const drawList = () => {
        const models = catalog(machine).ready;
        if (!models) return;
        const { model: current } = config();
        const check = on => (on ? icon("check") : null);
        const query = search.value.trim();
        const visible = models.filter(m => !m.hidden || m.id === current);
        const filtered = query
          ? visible
            .map(m => {
              const label = modelLabel(m);
              const provider = modelProvider(m.id);
              const score = scoreQuery(query, `${label} ${provider}`);
              return score == null ? null : { m, score };
            })
            .filter(Boolean)
            .sort((a, b) => b.score - a.score)
            .map(item => item.m)
          : visible;
        listSlot.replaceChildren(
          filtered.length
            ? h("div", {}, filtered.map(m => itemRow({
              lead: modelMark(m.id),
              label: modelLabel(m),
              sub: modelProvider(m.id) || null,
              value: check(m.id === current),
              cls: m.id === current ? "on" : "",
              onclick: () => {
                const nextHasEffort = levelsOf(models, m.id).length > 1;
                const finish = () => {
                  if (nextHasEffort) {
                    step = "effort";
                    search.value = "";
                    draw();
                  } else {
                    close();
                  }
                };
                if (m.id === current) finish();
                else pick({ model: m.id }, finish);
              },
            })))
            : h("div", { class: "note" }, "No matching models"),
        );
      };
      search.addEventListener("input", drawList);
      const root = h("div", {}, h("div", { class: "model-card" }, h("div", { class: "skeleton" })));
      const draw = () => {
        const models = catalog(machine).ready;
        if (!models) return;
        if (isDraft) fitDraft(models);
        const { model: current, reasoning } = config();
        const levels = levelsOf(models, current);
        const hasSlider = levels.length > 1;
        if (step == null || (!hasSlider && step === "effort")) {
          step = hasSlider ? "effort" : "models";
        }
        if (step === "effort") {
          const label = models.find(m => m.id === current)?.label || shortModel(current) || "Default";
          const idx = Math.max(0, levels.indexOf(reasoning));
          const effort = h("span", { class: "model-card-effort" }, reasoningName(levels[idx]));
          const header = h("button", {
            class: "model-card-head",
            "aria-label": `Change model: ${label}`,
            onclick: () => {
              step = "models";
              search.value = "";
              draw();
              search.focus();
            },
          },
            modelMark(current),
            h("span", { class: "model-card-title" },
              h("span", { class: "model-card-name" }, label),
              effort,
              icon("chevRight", "chev"),
            ),
            h("span", { class: "model-card-pad", "aria-hidden": "true" }),
          );
          const slider = pillSlider(
            levels,
            reasoning,
            name => { effort.textContent = name; },
            l => pick({ reasoning: l }),
          );
          root.replaceChildren(h("div", { class: "model-card" },
            header,
            slider,
            isWorking() ? h("div", { class: "model-card-note" }, "Changes apply from the next turn.") : "",
          ));
          return;
        }
        const back = hasSlider && h("button", {
          class: "model-back",
          "aria-label": "Back",
          onclick: () => { step = "effort"; search.value = ""; draw(); },
        }, icon("back"));
        drawList();
        root.replaceChildren(
          h("div", { class: "model-list-head" }, back || "", search),
          listSlot,
        );
        listSlot.querySelector(".item-row.on")?.scrollIntoView({ block: "nearest" });
      };
      const load = () => {
        const entry = catalog(machine, true);
        entry.promise.then(draw,
          e => root.replaceChildren(h("div", { class: "model-card" },
            h("div", { class: "note", style: { margin: "4px" } }, `Couldn't load the models: ${e.message}`))));
      };
      redrawModels = () => { if (root.isConnected) draw(); };
      load();
      return root;
    });
  }

  function pillSlider(levels, current, onPreview, onPick) {
    const idx = Math.max(0, levels.indexOf(current));
    const max = levels.length - 1;
    const frac = i => (max > 0 ? i / max : 0);
    const fill = h("div", { class: "pill-fill", "aria-hidden": "true" });
    const dots = h("div", { class: "pill-dots", "aria-hidden": "true" },
      levels.map((_, i) => h("span", { class: i < idx ? "on" : "" })));
    const thumb = h("div", { class: "pill-thumb", "aria-hidden": "true" });
    const input = h("input", {
      type: "range",
      class: "pill-range",
      min: "0",
      max: String(max),
      step: "1",
      value: String(idx),
      "aria-label": "Reasoning",
      "aria-valuetext": reasoningName(levels[idx]),
    });
    const track = h(
      "div",
      { class: "pill-track", style: { "--frac": String(frac(idx)), "--on": idx > 0 ? "1" : "0" } },
      fill,
      dots,
      thumb,
      input,
    );
    const sync = i => {
      const name = reasoningName(levels[i]);
      onPreview(name);
      input.setAttribute("aria-valuetext", name);
      track.style.setProperty("--frac", String(frac(i)));
      track.style.setProperty("--on", i > 0 ? "1" : "0");
      [...dots.children].forEach((dot, j) => dot.classList.toggle("on", j < i));
    };
    input.addEventListener("input", () => sync(Number(input.value)));
    input.addEventListener("change", () => {
      const next = levels[Number(input.value)];
      if (next && next !== current) onPick(next);
    });
    return track;
  }

  function fitDraft(models) {
    const entry = catalog(machine);
    const previous = models.find(model => model.id === draft.model);
    const chosen = previous || models.find(model => model.id === entry.default);
    draft.model = chosen?.id || "";
    const levels = levelsOf(models, draft.model);
    const saved = previous && levels.includes(draft.reasoning) ? draft.reasoning : "";
    const normal = draft.model === entry.default ? entry.defaultReasoning : "medium";
    draft.reasoning = saved || (levels.includes(normal) ? normal : levels.includes("medium") ? "medium" : levels[0] || "");
  }

  function projectSheet() {
    haptic(5);
    sheet(close => {
      const macs = ready();
      const check = on => (on ? icon("check") : null);
      const pickMac = m => {
        close();
        if (m === machine) return;
        machine = draft.machine = m;
        Object.assign(draft, { project: null, projects: [] });
        info = null;
        loadDraft();
      };
      const pickProject = p => {
        close();
        if (p === draft.project) return;
        draft.project = p;
        info = null;
        drawHeader();
        loadInfo();
      };
      return [
        h("h2", {}, "Project"),
        macs.length > 1 && h("div", { class: "group-label" }, "Mac"),
        macs.length > 1 && h("div", { class: "group" }, macs.map(m => itemRow({ iconName: "laptop", label: m.name,
          value: check(m.id === machine), cls: m.id === machine ? "on" : "", onclick: () => pickMac(m.id) }))),
        macs.length > 1 && h("div", { class: "group-label" }, "Project"),
        h("div", { class: "group" },
          itemRow({ lead: tile(null), label: "No project", value: check(!draft.project), cls: draft.project ? "" : "on", onclick: () => pickProject(null) }),
          draft.projects.map(p => itemRow({ lead: tile(p), label: p.name, value: check(p.id === draft.project),
            cls: p.id === draft.project ? "on" : "", onclick: () => pickProject(p.id) }))),
      ];
    });
  }

  async function loadDraft() {
    drawHeader();
    if (!machine) return;
    try {
      const p = await call(machine, "list_projects");
      draft.projects = p.projects.sort((a, b) => a.name.localeCompare(b.name));
      const recent = store.chats?.find(c => c.machine === machine);
      if (draft.project === null && recent?.project) draft.project = recent.project.id;
      if (!draft.projects.some(item => item.id === draft.project)) draft.project = null;
      drawHeader();
      loadInfo();
      const from = machine;
      catalog(machine).promise.then(models => {
        if (from !== machine) return;
        fitDraft(models);
        drawInfo();
      }, () => {});
    } catch (e) { toast({ title: "Couldn't load the options", body: e.message, kind: "error" }); }
  }

  async function create() {
    const typed = textarea.value.trim();
    if (creating || (!typed && !attached.length) || !machine) return;
    const text = withSkillRefs(typed);
    haptic(12);
    creating = true;
    updateComposer();
    // The picks may change while the chat is created; use the ones sent.
    const target = machine;
    const picks = { machine: target, project: draft.project, model: draft.model, reasoning: draft.reasoning };
    const images = takeImages();
    textarea.value = "";
    textarea.style.height = "auto";
    drawSkills();
    const bubble = userBubble({ parts: [...(text ? [{ kind: "text", text }] : []), ...images.parts] }, true);
    msgs.classList.remove("blank");
    $(".hero", msgs).classList.add("hide");
    msgs.insertBefore(bubble, working);
    workLabel.textContent = "Starting chat…";
    working.classList.remove("hide");
    toBottom(true);
    const args = { prompt: text };
    if (images.images.length) args.images = images.images;
    if (draft.project) args.project = draft.project;
    if (draft.model) args.model = draft.model;
    if (draft.reasoning) args.reasoning = draft.reasoning;
    try {
      const made = await call(target, "create_chat", args);
      images.done();
      prefs.set(picks);
      delete drafts[draftKey];
      if (made.sendError) {
        // The chat exists: open it with the message back in its composer.
        drafts[made.chatId] = typed;
        toast({ title: "Chat started, but the message wasn't sent", body: made.sendError, kind: "error" });
      } else {
        handoff = { chat: made.chatId, text: made.text };
      }
      location.replace(chatHash(target, made.chatId));
    } catch (e) {
      toast({ title: "Couldn't start the chat", body: e.message, kind: "error" });
      bubble.remove();
      working.classList.add("hide");
      msgs.classList.add("blank");
      $(".hero", msgs).classList.remove("hide");
      creating = false;
      textarea.value = typed;
      images.restore();
      textarea.dispatchEvent(new Event("input"));
    }
  }

  function drawHeader() {
    if (isDraft) {
      const project = draft.projects.find(p => p.id === draft.project);
      subEl.textContent = machine ? [project?.name, severalMacs() && machineName(machine)].filter(Boolean).join(" · ") || " " : " ";
    } else {
      titleEl.textContent = chatTitle(chat);
      subEl.textContent = chat.project?.name || " ";
    }
    updateComposer();
    drawInfo();
  }

  function down(reason) {
    const why = reason && (/offline|didn't answer/.test(reason) ? `${machineName(machine)} is offline` : reason);
    if (why) macOffline.replaceChildren(icon("alert"), why);
    macOffline.classList.toggle("hide", !why);
  }

  function onFrame(next) {
    if (next.error) return down(next.error);
    if (next.reset) { feedMessages.clear(); before = []; beforeChanges = []; }
    for (const m of next.messages) feedMessages.set(m.id, m);
    ids = next.ids;
    if (feedMessages.size > ids.length) {
      const keep = new Set(ids);
      for (const id of feedMessages.keys()) if (!keep.has(id)) feedMessages.delete(id);
    }
    frame = next;
    const was = chat?.status;
    const configured = chat?.model !== frame.chat.model || chat?.reasoning !== frame.chat.reasoning;
    chat = frame.chat;
    elsewhere.classList.toggle("hide", !chat.openElsewhere);
    seen.mark(chat);
    drawHeader();
    const infoKey = `${chat.status}|${chat.lastMessageAt}`;
    const settled = was === "working" && chat.status !== "working";
    if (configured || ((infoKey !== infoFor || chat.status === "working") && (settled || Date.now() - infoAt > 8000))) { infoFor = infoKey; loadInfo(); }
    compose();
    drawMessages();
  }

  function compose() {
    const runs = new Set(frame.turnChanges.map(c => c.turn));
    read = {
      messages: [...before, ...ids.map(id => feedMessages.get(id))],
      turnChanges: [...beforeChanges.filter(c => !runs.has(c.turn)), ...frame.turnChanges],
      pendingInput: frame.pendingInput,
      run: frame.run,
      failure: frame.failure,
      queued: frame.queued,
      olderRemaining: Math.max(0, frame.olderRemaining - before.length),
    };
  }

  // The feed follows the latest messages; earlier ones are read once.
  async function loadEarlier() {
    const first = read?.messages[0]?.id;
    if (!first) return;
    older.disabled = true;
    try {
      const view = await api("chat_view", { from: first, earlier: 40 });
      const at = view.read.messages.findIndex(m => m.id === first);
      before = [...view.read.messages.slice(0, Math.max(0, at)), ...before];
      beforeChanges = [...view.read.turnChanges, ...beforeChanges];
      keepAnchor = true;
      compose();
      drawMessages();
    } catch (e) {
      toast({ title: "Couldn't load earlier messages", body: e.message, kind: "error" });
    } finally {
      older.disabled = false;
    }
  }

  const feed = isDraft ? null : eventStream(chatStream(machine, id), onFrame, down);
  if (isDraft) loadDraft();
  return {
    kind: isDraft ? "new" : "chat",
    fromList,
    el,
    mounted() {
      updateComposer();
      if (isDraft && machine) textarea.focus();
    },
    destroy() { gone = true; feed?.stop(); offline.stop(); dockSize.disconnect(); clearInterval(clock); stopDictation(); attached.forEach(image => URL.revokeObjectURL(image.url)); },
  };
}

function parsePatch(patch) {
  const files = [];
  let file = null, hunk = null, oldNo = 0, newNo = 0;
  for (const line of patch.split("\n")) {
    if (line.startsWith("diff --git ")) {
      file = { path: line.match(/ b\/(.*)$/)?.[1] || line.slice(11), hunks: [], additions: 0, deletions: 0, note: "", lines: 0 };
      files.push(file);
      hunk = null;
    } else if (!file) {
      continue;
    } else if (line.startsWith("@@")) {
      const m = line.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@(.*)/);
      oldNo = Number(m?.[1] || 0);
      newNo = Number(m?.[2] || 0);
      hunk = { head: line, lines: [] };
      file.hunks.push(hunk);
    } else if (!hunk) {
      if (line.startsWith("+++ ") && line !== "+++ /dev/null") file.path = line.slice(4).replace(/^b\//, "");
      else if (line.startsWith("Binary files")) file.note = "Binary file";
    } else if (line[0] === "+") {
      hunk.lines.push(["add", null, newNo++, line.slice(1)]);
      file.additions++;
    } else if (line[0] === "-") {
      hunk.lines.push(["del", oldNo++, null, line.slice(1)]);
      file.deletions++;
    } else if (line[0] === " ") {
      hunk.lines.push(["ctx", oldNo++, newNo++, line.slice(1)]);
    }
  }
  for (const f of files) f.lines = f.hunks.reduce((n, h) => n + h.lines.length, 0);
  return files;
}

const FOLD_LINES = 400;

function diffFile(file) {
  const body = h("div", { class: "dbody" });
  const fill = () => {
    if (body.childElementCount) return;
    if (!file.hunks.length) { body.append(h("div", { class: "dnote" }, file.note || "No line changes")); return; }
    let widest = 0;
    for (const hunk of file.hunks) {
      body.append(h("div", { class: "dhunk" }, hunk.head));
      const rows = document.createDocumentFragment();
      for (const [kind, o, n, text] of hunk.lines) {
        const no = n ?? o;
        widest = Math.max(widest, no);
        rows.append(h("div", { class: `dl d${kind}` }, h("span", { class: "no" }, no), h("span", { class: "src" }, text || " ")));
      }
      body.append(rows);
    }
    body.style.setProperty("--nw", String(widest).length);
  };
  const slash = file.path.lastIndexOf("/");
  const head = h("summary", {}, icon("chevDown", "chev"), fileIcon(file.path),
    h("span", { class: "path" }, slash >= 0 ? h("span", { class: "dir" }, file.path.slice(0, slash + 1)) : null, file.path.slice(slash + 1)),
    h("span", { class: "plus" }, `+${file.additions}`), h("span", { class: "minus" }, `−${file.deletions}`));
  const el = h("details", { class: "dfile" }, head, body);
  el.addEventListener("toggle", () => el.open && fill());
  el.open = file.lines <= FOLD_LINES;
  return el;
}

function quotaLimit({ label, used, resetsAt, spent, limit }) {
  const money = value => `$${value.toFixed(2)}`;
  const amount = spent != null && limit != null ? `${money(spent)} of ${money(limit)}` : `${Math.round(used * 100)}% used`;
  const left = (resetsAt - Date.now()) / 1000;
  const reset = !resetsAt ? ""
    : left < 86400 ? `Resets in ${left < 3600 ? `${Math.max(1, Math.floor(left / 60))}m` : `${Math.floor(left / 3600)}h`}`
    : `Resets ${new Date(resetsAt).toLocaleDateString(undefined, { month: "short", day: "numeric" })}`;
  const fraction = Math.min(1, Math.max(0, used));
  const tone = fraction >= 0.9 ? "var(--danger)" : fraction >= 0.75 ? "var(--warning)" : "var(--accent)";
  return h("div", { class: "limit" },
    h("div", { class: "limit-head" }, h("span", {}, label), h("span", {}, amount)),
    h("div", { class: "meter", role: "meter", "aria-label": label, "aria-valuenow": Math.round(fraction * 100), "aria-valuemin": 0, "aria-valuemax": 100 },
      h("div", { style: { width: `${fraction * 100}%`, background: tone } })),
    reset && h("p", {}, reset));
}

function detailsView(machine, id, fromChat, chatFromList) {
  const cached = store.chats?.find(c => c.id === id && c.machine === machine);
  const back = () => { haptic(5); fromChat ? history.back() : go(chatHash(machine, id)); };
  const bar = h("div", { class: "bar floating" }, h("div", { class: "bar-card glass" },
    h("button", { class: "circle", "aria-label": "Back", onclick: back }, icon("back")),
    h("div", { class: "grow" }, h("div", { class: "t" }, "Chat details"), h("div", { class: "s" }, cached?.title || " ")),
    h("div", { class: "circle" })));
  const body = h("div", { class: "chat-details" }, h("div", { class: "skeleton", style: { height: "120px" } }));
  const offline = offlineBanner();
  const el = h("div", { class: "view" }, h("div", { class: "scroll" }, body), bar, offline.el);
  let gone = false;
  const poll = poller(async () => {
    try {
      const d = await call(machine, "chat_details", { chat: id });
      if (gone) return;
      const cost = d.spent.cost > 0 && d.spent.cost < 0.01 ? "<$0.01" : `$${d.spent.cost.toFixed(2)}`;
      body.replaceChildren(
        h("section", {},
          h("h2", {}, "Chat changes"),
          d.changes?.files ? h("a", { class: "turn-changes", href: `${chatHash(machine, id)}/changes/chat` }, icon("diff"),
            plural(d.changes.files, "file", "files"),
            h("span", { class: "plus" }, `+${d.changes.additions}`),
            h("span", { class: "minus" }, `−${d.changes.deletions}`), icon("chevRight", "chev"))
            : h("p", {}, d.changesError || "No changes yet")),
        h("section", {}, h("h2", {}, "Pull requests"), d.pullRequests.length
          ? d.pullRequests.map(pr => h("a", { class: "pr-link", href: pr.url, target: "_blank", rel: "noopener noreferrer" }, icon(prIcon(pr.url)), pr.state ? icon(`pr-${pr.state}`, `pr-state ${pr.state}`) : "", pr.label))
          : h("p", {}, "No PR links yet")),
        d.quota?.length ? h("section", {}, h("h2", {}, "Usage limits"), d.quota.map(quotaLimit)) : "",
        h("section", {}, h("h2", {}, "Current session"),
          h("p", {}, [plural(d.compactions, "compaction", "compactions"),
            d.contextUsage?.window > 0 && `${contextReadout(d.contextUsage)} context`, cost].filter(Boolean).join(" · "))));
    } catch (e) {
      if (!gone) body.replaceChildren(h("div", { class: "dempty" }, `Couldn't load details: ${e.message}`));
      throw e;
    }
  }, () => 15000);
  return { kind: "details", chatFromList, el, destroy() { gone = true; poll.stop(); offline.stop(); } };
}

function changesView(machine, id, turn, fromChat, chatFromList) {
  const whole = turn === "chat";
  const cached = store.chats?.find(c => c.id === id && c.machine === machine);
  const back = () => { haptic(5); fromChat ? history.back() : go(chatHash(machine, id)); };
  let gone = false;
  let loading = false;
  const refreshBtn = whole ? h("button", { class: "circle", "aria-label": "Refresh changes", onclick: () => { haptic(5); load(); } }, icon("refresh")) : null;
  const bar = h("div", { class: "bar floating" }, h("div", { class: "bar-card glass" },
    h("button", { class: "circle", "aria-label": "Back", onclick: back }, icon("back")),
    h("div", { class: "grow" }, h("div", { class: "t" }, whole ? "Chat changes" : "Turn changes"), h("div", { class: "s" }, cached?.title || " ")),
    refreshBtn || h("div", { class: "circle" })));
  const body = h("div", { class: "diff" }, h("div", { class: "skeleton", style: { height: "120px" } }));
  const offline = offlineBanner();
  const el = h("div", { class: "view" }, h("div", { class: "scroll" }, body), bar, offline.el);
  function load() {
    if (loading) return;
    loading = true;
    if (refreshBtn) refreshBtn.disabled = true;
    call(machine, whole ? "chat_changes" : "turn_changes", whole ? { chat: id } : { chat: id, turn }).then(d => {
      loading = false;
      if (refreshBtn) refreshBtn.disabled = false;
      if (gone) return;
      const files = parsePatch(d.patch || "");
      const notes = [!files.length && (whole ? "No changes in this chat" : "No changes this turn"), d.truncated && "The diff is too large to show whole."];
      body.replaceChildren(...notes.filter(Boolean).map(n => h("div", { class: "dempty" }, n)), ...files.map(diffFile));
    }, e => {
      loading = false;
      if (refreshBtn) refreshBtn.disabled = false;
      if (!gone) body.replaceChildren(h("div", { class: "dempty" }, `Couldn't load the changes: ${e.message}`));
    });
  }
  load();
  return { kind: "changes", chatFromList: fromChat && chatFromList, el, destroy() { gone = true; offline.stop(); } };
}

const drafts = {};

function reconcile(parent, nodes) {
  nodes.forEach((node, i) => {
    if (parent.children[i] !== node) parent.insertBefore(node, parent.children[i] || null);
  });
  while (parent.children.length > nodes.length) parent.lastElementChild.remove();
}

const prefs = {
  get: () => { try { return JSON.parse(localStorage.getItem("piron.new") || "{}"); } catch { return {}; } },
  set: value => localStorage.setItem("piron.new", JSON.stringify(value)),
};

function newDraft() {
  const online = ready();
  const saved = prefs.get();
  const machine = (online.find(m => m.id === selectedMac()?.id) || online.find(m => m.id === saved.machine) || online[0])?.id || null;
  return { machine, project: saved.project ?? null, model: saved.model || "", reasoning: saved.reasoning || "", projects: [] };
}

const MAX_IMAGES = 8;
const MAX_EDGE = 1600;
const KEEP_BYTES = 1 << 20;
const MODEL_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"];

async function imageFor(file) {
  const bitmap = await createImageBitmap(file);
  const scale = Math.min(1, MAX_EDGE / Math.max(bitmap.width, bitmap.height));
  let blob = file;
  if (scale < 1 || file.size > KEEP_BYTES || !MODEL_TYPES.includes(file.type)) {
    const canvas = document.createElement("canvas");
    canvas.width = Math.round(bitmap.width * scale);
    canvas.height = Math.round(bitmap.height * scale);
    const ctx = canvas.getContext("2d");
    // JPEG has no transparency; white is what a screenshot's clear parts look like.
    ctx.fillStyle = "#fff";
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    ctx.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
    blob = await new Promise((resolve, reject) => canvas.toBlob(b => (b ? resolve(b) : reject(new Error("the image couldn't be encoded"))), "image/jpeg", 0.85));
  }
  bitmap.close();
  const url = await new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result);
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });
  return { mimeType: blob.type, data: url.slice(url.indexOf(",") + 1), url: URL.createObjectURL(blob) };
}

function levelsOf(models, model) {
  const own = models.find(m => m.id === model)?.reasoningLevels;
  return own?.length ? own : DEFAULT_LEVELS;
}

const pushSupported = () => "serviceWorker" in navigator && "PushManager" in window && "Notification" in window && window.isSecureContext;

async function currentSubscription() {
  if (!pushSupported()) return null;
  const reg = await navigator.serviceWorker.ready;
  return reg.pushManager.getSubscription();
}

async function enablePush() {
  const permission = await Notification.requestPermission();
  if (permission !== "granted") throw new Error("Notifications are blocked for this site. Allow them in the browser's site settings.");
  const reg = await navigator.serviceWorker.ready;
  const { publicKey } = await post("/push/key");
  const key = b64.decode(publicKey);
  let sub = await reg.pushManager.getSubscription();
  // A subscription made with another key (a reset relay) can't be reused.
  const subKey = sub?.options.applicationServerKey && new Uint8Array(sub.options.applicationServerKey);
  if (subKey && (subKey.length !== key.length || !subKey.every((b, i) => b === key[i]))) {
    await sub.unsubscribe();
    sub = null;
  }
  sub ||= await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: key });
  await post("/push/subscribe", subscription(sub));
  return sub;
}

const subscription = sub => ({ ...sub.toJSON(), phones: [...links.values()].map(l => l.phone) });

function refreshPush() {
  currentSubscription()
    .then(sub => sub && Notification.permission === "granted" && post("/push/subscribe", subscription(sub)))
    .catch(() => {});
}

async function disablePush() {
  const sub = await currentSubscription();
  if (!sub) return;
  await post("/push/unsubscribe", { endpoint: sub.endpoint }).catch(() => {});
  await sub.unsubscribe();
}

function settingsSheet() {
  haptic(5);
  sheet((close, fill) => {
    const toggle = h("span", { class: "switch" });
    const testRow = itemRow({ iconName: "bell", label: "Send a test notification", cls: "hide", onclick: async () => {
      try {
        const sub = await currentSubscription();
        await post("/push/test", { endpoint: sub.endpoint });
        toast({ title: "Test sent", body: "Lock your phone to see it arrive.", kind: "done", timeout: 2600 });
      } catch (e) { toast({ title: "Test failed", body: e.message, kind: "error" }); }
    } });
    const pushRow = itemRow({ iconName: "bell", label: "Notifications", sub: "When a chat finishes, needs you, or fails", extra: toggle, onclick: async () => {
      haptic(8);
      const on = toggle.classList.contains("on");
      try {
        if (on) await disablePush(); else await enablePush();
      } catch (e) { toast({ title: "Couldn't change notifications", body: e.message, kind: "error", timeout: 6000 }); }
      syncPush();
    } });
    const pushNote = h("div", { class: "note" });
    async function syncPush() {
      if (!pushSupported()) {
        pushRow.disabled = true;
        pushNote.textContent = isIOS() && !isStandalone()
          ? "Add Piron to your Home Screen (Share → Add to Home Screen), then open it from there to enable notifications."
          : "This browser can't get notifications. Install Piron to your home screen, then try again.";
        return;
      }
      const on = !!(await currentSubscription()) && Notification.permission === "granted";
      toggle.classList.toggle("on", on);
      testRow.classList.toggle("hide", !on);
      pushNote.textContent = "Your computer stays quiet while you use it, and notifies you once it has had no keyboard or mouse input for 2 minutes.";
    }
    syncPush();

    const installSection = !isStandalone() && installPrompt
      ? [h("div", { class: "group" }, itemRow({
        iconName: "home", label: "Install Piron app", sub: "Add to your home screen as a standalone app",
        onclick: async () => { haptic(8); close(); await promptInstall(); },
      }))]
      : !isStandalone() && isIOS()
        ? [h("div", { class: "note" }, "For full-screen mode and notifications on iPhone, tap Share → Add to Home Screen.")]
        : [];

    const macRows = (store.machines || []).map(m => itemRow({
      iconName: "laptop", label: m.name,
      sub: withBattery(m, stateText(m)),
      value: glyph("dot", { ready: "var(--tone-done)", offline: "var(--tertiary)", unlinked: "var(--tone-input)" }[macState(m)]),
      extra: icon("chevRight", "chev"),
      onclick: () => fill(macPage(m, close)),
    }));
    const linkRow = itemRow({
      iconName: "plus", label: "Link a computer", sub: "Paste a pairing link from Piron Settings",
      onclick: () => { close(); pasteLinkSheet(); },
    });
    return [
      h("h2", {}, "Settings"),
      ...installSection,
      h("div", { class: "group" }, pushRow, testRow), pushNote,
      h("div", { class: "group" }, ...macRows, linkRow),
      h("div", { class: "note" }, "To link a computer, open Piron's Settings → Phone on it, choose Link phone, and scan the QR code or copy the link."),
      h("div", { class: "group" }, itemRow({ iconName: "logout", label: "Sign out", cls: "danger", onclick: async () => {
        await post("/auth/logout").catch(() => {});
        close();
        showSignIn();
      } })),
    ];
  });
}

function macPage(m, close) {
  const state = macState(m);
  const sub = { ready: versions(m), offline: "Offline. Open Piron on it.", unlinked: NOT_LINKED }[state];
  return [
    h("h2", {}, m.name),
    h("div", { class: "note", style: { marginTop: "-8px" } }, withBattery(m, sub)),
    state === "unlinked" ? h("div", { class: "group" }, itemRow({
      iconName: "key", label: "Paste pairing link", sub: "Finish linking this phone",
      onclick: () => { close(); pasteLinkSheet(); },
    })) : "",
    h("div", { class: "group" }, itemRow({ iconName: "trash", label: "Remove this computer", cls: "danger", onclick: async () => {
      if (!confirm(`Remove ${m.name}? It disconnects now. To add it again, link this phone from its Settings.`)) return;
      try {
        await post("/api/machines/remove", { id: m.id });
        await Seal.forget(m.id);
        await loadLinks();
        refreshPush();
        close();
        toast({ title: `${m.name} removed`, kind: "done" });
      }
      catch (e) { toast({ title: "Couldn't remove it", body: e.message, kind: "error" }); }
    } })),
  ];
}

if ("serviceWorker" in navigator) {
  navigator.serviceWorker.register("/sw.js").catch(e => console.warn("service worker:", e));
  navigator.serviceWorker.addEventListener("message", ({ data }) => {
    if (data?.type === "open") go(new URL(data.url, location.origin).hash || "#/");
    if (data?.type === "notice") {
      const n = data.notice;
      settle(n);
      current?.refresh?.();
      const target = n.machine && n.chat ? chatHash(n.machine, n.chat) : null;
      if (data.shown || (target && location.hash === target)) return;
      toast({ title: n.title, body: n.body, kind: n.kind, timeout: 6000, onclick: target ? () => go(target) : null });
    }
  });
}

(async () => {
  try { await loadLinks(); }
  catch (e) { toast({ title: "Couldn't read this phone's links", body: e.message, kind: "error", timeout: 8000 }); }
  if (location.hash.startsWith("#/pair/")) return route();
  try {
    const { signedIn, hasPasskey } = await post("/auth/status");
    if (!signedIn) return showSignIn(hasPasskey);
    if (location.hash.startsWith("#/new")) await loadMachines();
  } catch {
  }
  route();
  refreshPush();
})();
